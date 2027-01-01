use super::death_ml_loss_composed_fixtures::production_generation_with_source;
use super::fixture::{Harness, debug, id, run};
use super::parameter_spell_fixtures::exchange;
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::exiva::{COMMAND_TYPE_EXIVA_SETTINGS, Request};

fn postgres(
    name: &'static str,
    exercise: impl AsyncFnOnce(
        &Harness,
        &ComposedFreshAdmission<'_, '_, '_>,
        AdmittedSession,
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move |admin| {
                let h = Harness::create_with_admission_seed(admin, "f_p17", false, false).await?;
                let result = async {
                    let recovery = if name == LOST_ACK_CASE {
                        Some(super::house_transfer_fixtures::RecoverySource::start(&h).await?)
                    } else {
                        None
                    };
                    super::prepare_current_session(&h).await?;
                    h.seed_pvp_target().await?;
                    let seal = h.recovery.seal_current().map_err(debug)?;
                    let authority = h
                        .root
                        .open_character_authority(&seal)
                        .await
                        .map_err(debug)?;
                    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
                    let (controller, pin) = production_generation_with_source(
                        world, "content-1", Some(include_bytes!(
                            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                        )),
                    )?;
                    let active = controller.active().ok_or("active content")?;
                    let native = active.native_gameplay().ok_or("native content")?;
                    let room = pin.qualified_room().clone();
                    let cp = crate::foundation::ChannelContentPin::from_activation(
                        world, 1,
                        pin.identity().server_artifact_digest(),
                        pin.identity().client_artifact_digest(),
                        room.frame_binding().digest(), room.map_revision_digest(),
                        (2, 11, -7),
                    );
                    let mut deps = Dependencies::with_content(cp, room.clone(), native.spell_book().clone())?;
                    deps.combat_room = Some(room);
                    let mut owner = deps.owner(&h, &authority);
                    owner.active_generation = Some(active);
                    if let Some(recovery) = &recovery {
                        owner.evidence = &recovery.evidence;
                    }
                    let mut admitted = deps.admitted;
                    let current = super::FreshAdmissionStore::from_root(h.root.clone())
                        .current_session_at(admitted.game_session_id)
                        .await?
                        .0;
                    {
                        let mut runtime = deps.runtime.lock().await;
                        runtime.initialize_first_entry_position(deps.actor).map_err(debug)?;
                        runtime.bind_attacker_lease(deps.actor, admitted.game_session_id, current.current_character_lease()).map_err(debug)?;
                    }
                    deps.initialize(&owner).await;
                    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
                        .bind(id(41).as_slice()).execute(&h.pool).await?;
                    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
                    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                        .bind(id(42).as_slice()).bind(id(43).as_slice())
                        .bind(pin.identity().server_artifact_digest().as_slice())
                        .bind(pin.identity().client_artifact_digest().as_slice())
                        .bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
                    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
                    admitted.first_entry = FirstEntryOutcome::Positioned;
                    admitted.continuity.selected_capabilities =
                        SelectedCapabilities::select(owner.offered_capabilities(), &[6, 7, 147])
                            .ok_or("Exiva capabilities")?;
                    assert!(
                        admitted.item_fence.is_some(),
                        "fixture has a current item fence"
                    );
                    exercise(&h, &owner, admitted).await
                }
                .await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup?;
                eprintln!("POSTGRES_CASE_COMPLETED {name}");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Exiva PostgreSQL test thread panicked")?
        .map_err(Into::into)
}

async fn wire(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    payload: Vec<u8>,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let (mut replies, _) = exchange(
        owner,
        admitted,
        &[(COMMAND_TYPE_EXIVA_SETTINGS, payload)],
        false,
        false,
    )
    .await?;
    assert_eq!(replies.len(), 1);
    replies.pop().ok_or_else(|| "Exiva reply".into())
}

type PrivacySnapshot = (Option<(String, serde_json::Value)>, i64);

async fn snapshot(h: &Harness) -> TestResult<PrivacySnapshot> {
    let row = sqlx::query_as(
        "SELECT revision::text, preferences FROM game_character_spell_privacy
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_optional(&h.pool)
    .await?;
    let receipts = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_spell_privacy_receipts
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    Ok((row, receipts))
}

async fn assert_refused(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    request: Vec<u8>,
) -> TestResult {
    let before = snapshot(h).await?;
    assert_eq!(
        wire(owner, &mut admitted, request).await?,
        (CommandStatus::Rejected, vec![0])
    );
    assert_eq!(snapshot(h).await?, before);
    Ok(())
}

#[test]
fn f_p17_malformed_opcode_is_refused_without_a_privacy_write() -> TestResult {
    postgres(
        "f_p17_malformed_opcode_is_refused_without_a_privacy_write",
        async |h, owner, admitted| assert_refused(h, owner, admitted, vec![255]).await,
    )
}

#[test]
fn f_p17_unresolved_name_is_refused_without_a_privacy_write() -> TestResult {
    postgres(
        "f_p17_unresolved_name_is_refused_without_a_privacy_write",
        async |h, owner, admitted| {
            let mut request = vec![6];
            request.extend(b"Missing Witness");
            assert_refused(h, owner, admitted, request).await
        },
    )
}

#[test]
fn f_p17_unknown_guild_is_refused_without_a_privacy_write() -> TestResult {
    postgres(
        "f_p17_unknown_guild_is_refused_without_a_privacy_write",
        async |h, owner, admitted| {
            let mut request = vec![3];
            request.extend(id(124));
            assert_refused(h, owner, admitted, request).await
        },
    )
}

async fn seed_guild(h: &Harness, guild: [u8; 16], state: i16) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_guilds(guild_id,world_id,name,state,formation_deadline,revision,created_at)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Fixture Guild',$3,9999999999,1,1)",
    )
    .bind(guild.as_slice())
    .bind(id(42).as_slice())
    .bind(state)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

#[test]
fn f_p17_disbanded_guild_is_refused_even_in_the_same_world() -> TestResult {
    postgres(
        "f_p17_disbanded_guild_is_refused_even_in_the_same_world",
        async |h, owner, admitted| {
            let guild = id(125);
            seed_guild(h, guild, 4).await?;
            let mut request = vec![3];
            request.extend(guild);
            assert_refused(h, owner, admitted, request).await
        },
    )
}

async fn seed_full_list(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    key: &str,
) -> TestResult {
    assert_eq!(
        wire(owner, admitted, vec![0, 2]).await?,
        (CommandStatus::Accepted, vec![1])
    );
    // Seed a full list directly so only the overflow edit goes through the route.
    let full: Vec<_> = (1..=202)
        .filter(|n| !matches!(*n, 101 | 125))
        .map(id)
        .collect();
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    assert_eq!(
        sqlx::query(
            "UPDATE game_character_spell_privacy
             SET preferences=jsonb_set(preferences,ARRAY[$2::text],$3)
             WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(id(41).as_slice())
        .bind(key)
        .bind(serde_json::to_value(&full)?)
        .execute(&mut *tx)
        .await?
        .rows_affected(),
        1
    );
    tx.commit().await?;
    Ok(())
}

#[test]
fn f_p17_full_player_list_refuses_the_next_known_player() -> TestResult {
    postgres(
        "f_p17_full_player_list_refuses_the_next_known_player",
        async |h, owner, mut admitted| {
            seed_full_list(h, owner, &mut admitted, "player_whitelist").await?;
            let mut request = vec![1];
            request.extend(id(101));
            assert_refused(h, owner, admitted, request).await
        },
    )
}

#[test]
fn f_p17_full_guild_list_refuses_the_next_active_guild() -> TestResult {
    postgres(
        "f_p17_full_guild_list_refuses_the_next_active_guild",
        async |h, owner, mut admitted| {
            let guild = id(125);
            seed_guild(h, guild, 2).await?;
            seed_full_list(h, owner, &mut admitted, "guild_whitelist").await?;
            let mut request = vec![3];
            request.extend(guild);
            assert_refused(h, owner, admitted, request).await
        },
    )
}

#[test]
fn f_p17_reused_command_id_with_changed_intent_cannot_replace_saved_modes() -> TestResult {
    postgres(
        "f_p17_reused_command_id_with_changed_intent_cannot_replace_saved_modes",
        async |h, owner, mut admitted| {
            let command = admitted.continuity.next_command_id;
            assert_eq!(
                wire(owner, &mut admitted, vec![0, 2]).await?,
                (CommandStatus::Accepted, vec![1])
            );
            let before = snapshot(h).await?;
            assert_eq!(before.1, 1);
            // Call the durable owner with the original identity to exercise its receipt
            // after the transport's retained result is no longer available.
            let changed = Request::decode(&[0, 4]).ok_or("valid replacement modes")?;
            assert_eq!(
                owner.exiva_settings(admitted, command, changed).await,
                Some(vec![1])
            );
            assert_eq!(snapshot(h).await?, before);
            assert_eq!(
                wire(owner, &mut admitted, vec![5]).await?,
                (CommandStatus::Accepted, vec![2, 2, 0])
            );
            Ok(())
        },
    )
}

#[test]
fn f_p17_stale_generation_cannot_edit_or_replay_a_settings_receipt() -> TestResult {
    postgres(
        "f_p17_stale_generation_cannot_edit_or_replay_a_settings_receipt",
        async |h, owner, mut admitted| {
            let original = admitted.continuity.next_command_id;
            assert_eq!(
                wire(owner, &mut admitted, vec![0, 2]).await?,
                (CommandStatus::Accepted, vec![1])
            );
            let before = snapshot(h).await?;
            let fence = admitted.item_fence.as_mut().ok_or("current fence")?;
            fence.character_lease_generation += 1;
            let request = Request::decode(&[0, 8]).ok_or("settings request")?;
            for command in [original, original + 1] {
                assert_eq!(
                    owner
                        .exiva_settings(admitted, command, request.clone())
                        .await,
                    Some(vec![0]),
                    "an obsolete fence must not authorize command {command}"
                );
                assert_eq!(snapshot(h).await?, before);
            }
            Ok(())
        },
    )
}

#[test]
fn f_p17_permission_options_round_trip_at_their_wire_bits() -> TestResult {
    postgres(
        "f_p17_permission_options_round_trip_at_their_wire_bits",
        async |h, owner, mut admitted| {
            // Crystal 201189f8 protocolgame.cpp:11919-11924 emits the options in
            // source order. The Oteryn v1 adapter packs those options into one byte
            // and reserves bit 1 for the named player list.
            assert_eq!(
                wire(owner, &mut admitted, vec![5]).await?,
                (CommandStatus::Accepted, vec![2, 30, 0])
            );
            for (key, mask) in [
                ("allow_all", 1),
                ("allow_own_guild", 4),
                ("allow_own_party", 8),
                ("allow_vip_list", 16),
                ("allow_player_whitelist", 2),
                ("combined", 26),
                ("combined", 30),
            ] {
                assert_eq!(
                    wire(owner, &mut admitted, vec![0, mask]).await?,
                    (CommandStatus::Accepted, vec![1])
                );
                assert_eq!(
                    wire(owner, &mut admitted, vec![5]).await?,
                    (CommandStatus::Accepted, vec![2, mask, 0])
                );
                if key != "combined" {
                    let (row, _) = snapshot(h).await?;
                    let (_, stored) = row.ok_or("saved preferences")?;
                    assert_eq!(stored[key].as_bool(), Some(true), "{key} has mask {mask}");
                }
            }
            Ok(())
        },
    )
}

#[test]
fn f_p17_privacy_grants_and_war_exception_apply_across_pvp_modes() -> TestResult {
    postgres(
        "f_p17_privacy_grants_and_war_exception_apply_across_pvp_modes",
        async |h, owner, admitted| {
            use crate::durability::spell_item_transaction as spell_tx;
            use crate::durability::spell_privacy::{ExivaDecision, ExivaPreferences};
            use crate::foundation::{CommandId, CommandRef};

            // Crystal 201189f8 src/creatures/players/player.cpp:13791-13838.
            // With restrictions enabled on all worlds, any enabled matching
            // permission grants access. Oteryn also grants access to active war
            // opponents in every world (PKG6 owner decision, 2026-10-30).
            let fence = admitted.item_fence.ok_or("caster item fence")?;
            let content = owner
                .active_generation
                .and_then(|active| active.native_gameplay())
                .ok_or("native content")?;
            let caster = id(41);
            let target = id(101);
            let caster_guild = id(120);
            let target_guild = id(121);
            let world = id(42);
            let party = id(122);
            let war = id(123);
            let permit = owner
                .optional_spell_lane_permit()
                .await
                .ok_or("spell lane")?;

            let command = CommandRef::new(
                admitted.game_session_id,
                CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
            );
            for world_type in [1_i16, 2, 3, 4, 5] {
                for (permission, expected) in [
                    ("no permission", ExivaDecision::Denied),
                    ("active war", ExivaDecision::Allowed),
                    ("allow all", ExivaDecision::Allowed),
                    ("own guild", ExivaDecision::Allowed),
                    ("guild list", ExivaDecision::Allowed),
                    ("own party", ExivaDecision::Allowed),
                    ("target VIP", ExivaDecision::Allowed),
                    ("named player", ExivaDecision::Allowed),
                    ("disabled lists", ExivaDecision::Denied),
                    ("hidden staff during war", ExivaDecision::HiddenStaff),
                ] {
                    let mut tx = h.pool.begin().await?;
                    sqlx::query("SET LOCAL session_replication_role=replica")
                        .execute(&mut *tx)
                        .await?;
                    sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',$2,20,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'p17-fixture')")
                        .bind(world.as_slice()).bind(world_type).execute(&mut *tx).await?;
                    sqlx::query("INSERT INTO game_character_spell_access(character_id,staff_access,source_policy,source_policy_digest) VALUES(encode($1,'hex')::uuid,false,'p17-fixture',$3),(encode($2,'hex')::uuid,$4,'p17-fixture',$3) ON CONFLICT(character_id) DO UPDATE SET staff_access=excluded.staff_access")
                        .bind(caster.as_slice()).bind(target.as_slice()).bind([0_u8; 32].as_slice())
                        .bind(permission == "hidden staff during war").execute(&mut *tx).await?;
                    sqlx::query("INSERT INTO game_guilds(guild_id,world_id,name,state,formation_deadline,revision,created_at) VALUES(encode($1,'hex')::uuid,encode($3,'hex')::uuid,'Caster Guild',2,9999999999,1,1),(encode($2,'hex')::uuid,encode($3,'hex')::uuid,'Target Guild',2,9999999999,1,1)")
                        .bind(caster_guild.as_slice()).bind(target_guild.as_slice())
                        .bind(world.as_slice()).execute(&mut *tx).await?;
                    sqlx::query("INSERT INTO game_guild_members(character_id,guild_id,rank_level,joined_at) VALUES(encode($1,'hex')::uuid,encode($3,'hex')::uuid,1,1),(encode($2,'hex')::uuid,encode($4,'hex')::uuid,2,1)")
                        .bind(caster.as_slice()).bind(target.as_slice()).bind(caster_guild.as_slice())
                        .bind(if permission == "own guild" { caster_guild } else { target_guild }.as_slice())
                        .execute(&mut *tx).await?;
                    sqlx::query("INSERT INTO game_parties(party_id,world_id,leader_character_id,revision,next_seq) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,3)")
                        .bind(party.as_slice()).bind(world.as_slice()).bind(target.as_slice()).execute(&mut *tx).await?;
                    sqlx::query("INSERT INTO game_party_members(character_id,party_id,seq,presence_state) VALUES(encode($1,'hex')::uuid,encode($3,'hex')::uuid,1,2),(encode($2,'hex')::uuid,encode($3,'hex')::uuid,2,2)")
                        .bind(target.as_slice()).bind(caster.as_slice()).bind(party.as_slice()).execute(&mut *tx).await?;
                    sqlx::query("INSERT INTO game_vip_lists(account_id,world_id) SELECT account_id,world_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
                        .bind(target.as_slice()).execute(&mut *tx).await?;
                    sqlx::query("INSERT INTO game_vip_entries(account_id,world_id,character_id,entry_no) SELECT account_id,world_id,encode($2,'hex')::uuid,1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
                        .bind(target.as_slice()).bind(caster.as_slice()).execute(&mut *tx).await?;
                    if matches!(permission, "active war" | "hidden staff during war") {
                        sqlx::query("INSERT INTO game_guild_wars(war_id,world_id,declaring_guild,opposing_guild,state,frag_limit,duration_days,declared_at,started_at,ends_at) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,2,10,7,1,1,9223372036854775807)")
                            .bind(war.as_slice()).bind(world.as_slice()).bind(caster_guild.as_slice())
                            .bind(target_guild.as_slice()).execute(&mut *tx).await?;
                    }
                    let preferences = ExivaPreferences {
                        allow_all: matches!(permission, "allow all" | "hidden staff during war"),
                        allow_own_guild: permission == "own guild",
                        allow_own_party: permission == "own party",
                        allow_vip_list: permission == "target VIP",
                        allow_player_whitelist: permission == "named player",
                        allow_guild_whitelist: permission == "guild list",
                        player_whitelist: if permission == "no permission" {
                            vec![]
                        } else {
                            vec![caster]
                        },
                        guild_whitelist: if permission == "no permission" {
                            vec![]
                        } else {
                            vec![caster_guild]
                        },
                    };
                    sqlx::query("INSERT INTO game_character_spell_privacy(character_id,revision,preferences,last_receipt) VALUES(encode($1,'hex')::uuid,1,$2,encode($1,'hex')::uuid)")
                        .bind(target.as_slice()).bind(serde_json::to_value(preferences)?).execute(&mut *tx).await?;

                    let authority = spell_tx::assert_spell_item_authority_in_transaction(
                        &mut tx,
                        &permit,
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fence,
                        command,
                        content.source_digest(),
                    )
                    .await
                    .map_err(debug)?;
                    let actual =
                        crate::durability::spell_privacy::read_exiva_decision_in_transaction(
                            &mut tx, &authority, target,
                        )
                        .await
                        .map_err(debug)?;
                    assert_eq!(actual, expected, "world type {world_type}: {permission}");
                    tx.rollback().await?;
                }
            }
            Ok(())
        },
    )
}

const LOST_ACK_CASE: &str = "f_p17_reconnect_replays_the_unread_edit_acknowledgement_once";

#[test]
fn f_p17_reconnect_replays_the_unread_edit_acknowledgement_once() -> TestResult {
    postgres(LOST_ACK_CASE, async |h, owner, admitted| {
        use crate::foundation::{AuthenticatedTransportRefV1, GameSessionId};
        use crate::gameplay_transport::connection::{
            ConnectionEnd, ConnectionIdentifiers, ControlLossResult, IDLE_LIVENESS, admit_frame,
            serve_admitted,
        };
        use crate::gameplay_transport::tcp_tls::write_frame;
        use oteryn_protocol_oteryn::recovery::{
            ClientResumeValue, decode_server_resume_accepted, encode_client_resume,
        };
        use oteryn_protocol_oteryn::{
            ClientCommandValue, MessageType, decode_command_result, decode_wire_envelope,
            encode_client_command,
        };
        use std::time::Duration;
        use tokio::io::AsyncWriteExt;

        struct Replacement(AuthenticatedTransportRefV1);
        impl ConnectionIdentifiers for Replacement {
            fn game_session_id(&self) -> Option<GameSessionId> {
                None
            }

            fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
                Some(self.0)
            }
        }

        let original = admitted.continuity.next_command_id;
        let encode = |generation| {
            encode_client_command(
                generation,
                &ClientCommandValue {
                    command_id: original,
                    command_type: COMMAND_TYPE_EXIVA_SETTINGS,
                    payload: &[0, 2],
                },
            )
            .map_err(debug)
        };
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
        let driving = async {
            let sequence = snapshot_sequence(&mut client).await?;
            let command = encode(admitted.continuity.connection_generation)?;
            write_frame(&mut client, &command).await?;
            // Close the write half and leave the command result unread. The serve loop
            // can finish the transaction and retain its reply before it handles EOF.
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(sequence)
        };
        let reference = crate::foundation::CommandRef::new(
            admitted.game_session_id,
            crate::foundation::CommandId::new(original).map_err(debug)?,
        );
        let (served, reached) = crate::durability::with_store_commit_ack_loss_at(
            "gameplay_transport/exiva_settings.rs",
            crate::durability::observe_store_command_commit(
                reference,
                |_| {},
                tokio::time::timeout(
                    Duration::from_secs(30),
                    super::fixture::join_two(serving, driving),
                ),
            ),
        )
        .await;
        assert!(reached, "lost the Exiva settings COMMIT acknowledgment");
        let (end, last_applied) = served?;
        let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
            return Err(format!("original transport ended with {end:?}").into());
        };
        let last_applied = last_applied?;
        drop(client);
        assert_eq!(lost.continuity.next_command_id, original + 1);
        let committed = snapshot(h).await?;
        assert_eq!(committed.1, 1);
        let (revision, _) = committed.0.as_ref().ok_or("committed settings")?;
        assert_eq!(revision, "1");

        owner.root.await_ready().await?;
        assert_eq!(
            owner
                .lose_control_for_cause(lost, Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded
        );

        let token = super::house_transfer_fixtures::RecoverySource::token(81)?;
        let replacement =
            Replacement(AuthenticatedTransportRefV1::decode(&[81; 16]).map_err(debug)?);
        let frame = encode_client_resume(&ClientResumeValue {
            game_session_id: lost.game_session_id,
            reconnect_material: token.as_bytes(),
            last_applied_server_sequence: last_applied,
            schema_revision: 1,
            client_build_id: "f-p17",
            supported_capabilities: lost.continuity.selected_capabilities.as_slice(),
        })
        .map_err(debug)?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async {
            let resumed = admit_frame(&mut server, &frame, owner, &replacement)
                .await
                .map_err(debug)?;
            assert_eq!(resumed.game_session_id, lost.game_session_id);
            assert_eq!(
                resumed.continuity.connection_generation,
                lost.continuity.connection_generation + 1
            );
            assert_eq!(resumed.continuity.next_command_id, original + 1);
            let end = serve_admitted(&mut server, resumed, owner, IDLE_LIVENESS).await;
            assert!(
                matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
                "{end:?}"
            );
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let driving = async {
            use super::item_look_fixtures::read_frame;
            let first_frame = read_frame(&mut client).await?;
            let first = decode_wire_envelope(&first_frame).map_err(debug)?;
            assert_eq!(first.message_type(), MessageType::ServerResumeAccepted);
            let accepted = decode_server_resume_accepted(first.payload()).map_err(debug)?;
            assert_eq!(accepted.game_session_id, lost.game_session_id);
            assert_eq!(
                accepted.connection_generation,
                lost.continuity.connection_generation + 1
            );
            assert_eq!(accepted.next_command_id, original + 1);
            snapshot_sequence(&mut client).await?;
            write_frame(&mut client, &encode(accepted.connection_generation)?).await?;
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::CommandResult {
                    assert_eq!(
                        envelope.connection_generation(),
                        accepted.connection_generation
                    );
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(result.command_id, original);
                    assert_eq!(result.status, CommandStatus::DuplicateReplay);
                    assert_eq!(result.payload, &[1]);
                    break;
                }
            }
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        tokio::time::timeout(Duration::from_secs(30), async {
            tokio::try_join!(serving, driving)
        })
        .await??;
        assert_eq!(snapshot(h).await?, committed);

        let replacement_intent = Request::decode(&[0, 4]).ok_or("valid settings request")?;
        for command in [original, original + 1] {
            assert_eq!(
                owner
                    .exiva_settings(lost, command, replacement_intent.clone())
                    .await,
                Some(vec![0]),
                "obsolete connection generation, command {command}",
            );
        }
        assert_eq!(snapshot(h).await?, committed);
        Ok(())
    })
}

async fn snapshot_sequence(client: &mut tokio::io::DuplexStream) -> TestResult<u64> {
    use oteryn_protocol_oteryn::{MessageType, decode_wire_envelope};
    loop {
        let frame = super::item_look_fixtures::read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::SnapshotCommit {
            return Ok(envelope.server_sequence());
        }
    }
}

#[test]
fn f_p17_guild_name_list_and_permission_are_world_scoped() -> TestResult {
    postgres(
        "f_p17_guild_name_list_and_permission_are_world_scoped",
        async |h, owner, mut admitted| {
            let guild = id(125);
            seed_guild(h, guild, 2).await?;
            for edit in [b"\x08Fixture Guild".to_vec(), vec![9, 0]] {
                assert_eq!(
                    wire(owner, &mut admitted, edit).await?,
                    (CommandStatus::Accepted, vec![1])
                );
            }
            let before = snapshot(h).await?;
            let mut list = vec![3, 0, 1];
            list.extend(guild);
            list.push(13);
            list.extend(b"Fixture Guild");
            assert_eq!(
                wire(owner, &mut admitted, vec![7]).await?,
                (CommandStatus::Accepted, list)
            );
            assert_eq!(snapshot(h).await?, before);
            let mut remove = vec![4];
            remove.extend(guild);
            assert_eq!(
                wire(owner, &mut admitted, remove).await?,
                (CommandStatus::Accepted, vec![1])
            );
            assert_eq!(
                wire(owner, &mut admitted, vec![7]).await?,
                (CommandStatus::Accepted, vec![3, 0, 0])
            );
            Ok(())
        },
    )
}
