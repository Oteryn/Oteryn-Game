//! Framed Cube and concoction commands against the production item owners.
use super::cyclopedia_fixtures::support::{exchange, exchange_inventory};
use super::fixture::{Harness, debug, id};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
    reset,
};
use crate::content::item_ref::ItemDefinitionIndex;
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::potion_durations::{
    COMMAND_TYPE_POTION_DURATIONS_QUERY, PotionDuration, PotionDurations,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};

const CUBE: &str = "oteryn:item.tibia.i36827";
const WEALTH: &str = "oteryn:item.tibia.i36727";

#[test]
fn f_w09_cube_reward_is_consumed_and_appears_in_the_live_duration_query() -> TestResult {
    run(
        "f_w09_cube_reward_is_consumed_and_appears_in_the_live_duration_query",
        &[105],
        async |h, owner, mut admitted, index| {
            super::admitted_wire_fixtures::drive(owner, &mut admitted, async |peer| {
                let cube = definition_intent(index, CUBE)?;
                // Main backpack is handle 1, Cube is handle 2, and the mint
                // must issue a new handle when it refreshes the carried view.
                let potion = oteryn_protocol_oteryn::world_object::encode_use_item_intent(
                    std::num::NonZeroU64::new(3).ok_or("minted potion handle")?,
                );
                for (intent, expected) in [(cube, vec![(WEALTH.to_owned(), 1)]), (potion, vec![])] {
                    let reply = peer
                        .send(peer.next, COMMAND_TYPE_USE_INTENT, &intent)
                        .await?;
                    assert_eq!(
                        decode_use_result(&reply).map_err(debug)?,
                        UseDisposition::Committed
                    );
                    let held = carried(h).await?;
                    assert_eq!(
                        held.into_iter()
                            .filter(|(key, _)| key == CUBE || key == WEALTH)
                            .collect::<Vec<_>>(),
                        expected
                    );
                }
                assert_eq!(h.count("game_item_use_records").await?, 2);
                let effect_ms: i64 = sqlx::query_scalar(
                    "SELECT (extract(epoch FROM (expires_at - started_at)) * 1000)::bigint
                     FROM game_character_concoction_effects WHERE concoction='wealth_duplex'",
                )
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(effect_ms, 3_600_000);
                let payload = peer
                    .send(peer.next, COMMAND_TYPE_POTION_DURATIONS_QUERY, &[])
                    .await?;
                assert_eq!(
                    PotionDurations::decode(&payload)
                        .ok_or("duration reply")?
                        .active,
                    [PotionDuration {
                        source: 1,
                        item_id: 36727,
                        percent: 0,
                        remaining_ms: u64::try_from(effect_ms)?
                    }]
                );
                Ok(())
            })
            .await
        },
    )
}

#[test]
fn f_w09_cube_rejection_sampling_uses_the_next_byte_at_the_pool_boundary() -> TestResult {
    // Crystal 201189f8 data/scripts/actions/items/drome_cube.lua:2-27
    // uses one uniform draw from an ordered pool of twenty items. These source
    // units hash to 240,98 and 255,163, so the rejected bytes must not select
    // pool positions 0 and 15. Their successors select positions 18 and 3.
    run(
        "f_w09_cube_rejection_sampling_uses_the_next_byte_at_the_pool_boundary",
        &[167, 247],
        async |h, owner, mut admitted, index| {
            for _ in 0..2 {
                use_definition(owner, &mut admitted, index, CUBE, UseDisposition::Committed)
                    .await?;
            }
            assert_eq!(
                carried(h).await?,
                [
                    ("oteryn:item.tibia.i36726".to_owned(), 1),
                    ("oteryn:item.tibia.i36741".to_owned(), 1),
                ]
            );
            let draws: Vec<(Vec<u8>, i16, String)> = sqlx::query_as(
                "SELECT uuid_send(u.source_item_instance_id), p.reward_index, u.flask_definition_production_key
                 FROM game_drome_cube_uses p JOIN game_item_use_records u USING(transaction_id)
                 ORDER BY u.source_item_instance_id",
            ).fetch_all(&h.pool).await?;
            assert_eq!(
                draws,
                [
                    (id(167).to_vec(), 18, "oteryn:item.tibia.i36741".to_owned()),
                    (id(247).to_vec(), 3, "oteryn:item.tibia.i36726".to_owned()),
                ]
            );
            assert_eq!(h.count("game_item_use_records").await?, 2);
            Ok(())
        },
    )
}

#[test]
fn f_w09_stale_handle_and_missing_cube_refuse_without_changing_inventory() -> TestResult {
    run(
        "f_w09_stale_handle_and_missing_cube_refuse_without_changing_inventory",
        &[105],
        async |h, owner, mut admitted, index| {
            use_definition(owner, &mut admitted, index, CUBE, UseDisposition::Committed).await?;
            let before = carried(h).await?;
            let stale = oteryn_protocol_oteryn::world_object::encode_use_item_intent(
                std::num::NonZeroU64::new(2).ok_or("former cube handle")?,
            );
            let next = admitted.continuity.next_command_id;
            let (_, reply) =
                exchange(owner, &mut admitted, next, COMMAND_TYPE_USE_INTENT, &stale).await?;
            assert_eq!(
                decode_use_result(&reply).map_err(debug)?,
                UseDisposition::StaleState
            );
            assert_eq!(carried(h).await?, before);
            use_definition(
                owner,
                &mut admitted,
                index,
                CUBE,
                UseDisposition::NothingToUse,
            )
            .await?;
            assert_eq!(carried(h).await?, before);
            assert_eq!(h.count("game_item_use_records").await?, 1);
            Ok(())
        },
    )
}

#[test]
fn f_w09_wealth_cooldown_refuses_before_spending_and_expires_at_the_boundary() -> TestResult {
    // Crystal 201189f8 data/libs/systems/concoctions.lua:179-199
    // and config.lua.dist:310 check the 24-hour cooldown before applying
    // the one-hour effect and removing the source.
    run(
        "f_w09_wealth_cooldown_refuses_before_spending_and_expires_at_the_boundary",
        &[105, 182],
        async |h, owner, mut admitted, index| {
            use_definition(owner, &mut admitted, index, CUBE, UseDisposition::Committed).await?;
            use_definition(owner, &mut admitted, index, CUBE, UseDisposition::Committed).await?;
            use_definition(
                owner,
                &mut admitted,
                index,
                WEALTH,
                UseDisposition::Committed,
            )
            .await?;
            let before = carried(h).await?;
            assert!(before.contains(&(WEALTH.to_owned(), 1)));
            sqlx::query("UPDATE f_w09_clock SET at=at+interval '23 hours 59 minutes 59 seconds'")
                .execute(&h.pool)
                .await?;
            use_definition(
                owner,
                &mut admitted,
                index,
                WEALTH,
                UseDisposition::Exhausted,
            )
            .await?;
            assert_eq!(carried(h).await?, before);
            assert_eq!(h.count("game_character_concoction_effects").await?, 1);
            sqlx::query("UPDATE f_w09_clock SET at=at+interval '1 second'")
                .execute(&h.pool)
                .await?;
            use_definition(
                owner,
                &mut admitted,
                index,
                WEALTH,
                UseDisposition::Committed,
            )
            .await?;
            assert!(!carried(h).await?.iter().any(|(key, _)| key == WEALTH));
            assert_eq!(h.count("game_character_concoction_effects").await?, 2);
            assert_eq!(h.count("game_item_use_records").await?, 4);
            Ok(())
        },
    )
}

#[test]
fn f_w09_kooldown_aid_committed_before_disconnect_replays_and_resets_once() -> TestResult {
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::connection::{
        ControlLossResult, ControllerBinding, FreshAdmissionAuthority,
    };
    use std::time::Duration;

    const AID: &str = "oteryn:item.tibia.i36723";
    run(
        "f_w09_kooldown_aid_committed_before_disconnect_replays_and_resets_once",
        &[124, 129],
        async |h, owner, mut admitted, index| {
            use_definition(owner, &mut admitted, index, CUBE, UseDisposition::Committed).await?;
            use_definition(owner, &mut admitted, index, CUBE, UseDisposition::Committed).await?;
            assert_eq!(carried(h).await?, [(AID.to_owned(), 2)]);
            let actor = admitted.runtime_actor.ok_or("actor")?;
            let session = admitted.game_session_id;
            let spell = "oteryn:spell.light_healing";
            let deadline = owner
                .owner_now()
                .checked_add(3_600_000_000)
                .map_err(debug)?;
            {
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                states
                    .get_mut(&runtime, actor, session)
                    .ok_or("spell state")?
                    .cooldowns
                    .spells
                    .insert(spell.into(), deadline);
            }

            let (current, _) =
                crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(session)
                    .await?;
            admitted.controller = Some(ControllerBinding {
                transport: current.current_transport().ok_or("controller transport")?,
                account_id: id(40),
            });
            let next = admitted.continuity.next_command_id;
            let reference = CommandRef::new(session, CommandId::new(next).map_err(debug)?);
            let wire = definition_intent(index, AID)?;
            let lost = disconnect_after_commit(h, owner, admitted, &wire).await?;
            assert_eq!(carried(h).await?, [(AID.to_owned(), 1)]);
            assert_eq!(h.count("game_character_concoction_effects").await?, 1);
            {
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                assert_eq!(
                    states
                        .get(&runtime, actor, session)
                        .ok_or("retained spell state")?
                        .cooldowns
                        .spells
                        .get(spell),
                    Some(&deadline)
                );
            }
            owner.root.await_ready().await?;
            assert_eq!(
                owner
                    .lose_control_for_cause(lost, Duration::ZERO, None)
                    .await,
                ControlLossResult::Recorded
            );
            let (mut resumed, reply) = super::item_mutation_receipt::resume_replay_command(
                owner,
                lost,
                reference,
                COMMAND_TYPE_USE_INTENT,
                &wire,
                admitted.continuity.server_sequence,
            )
            .await?;
            assert_eq!(
                decode_use_result(&reply).map_err(debug)?,
                UseDisposition::Committed
            );
            assert_eq!(
                resumed.continuity.connection_generation,
                admitted.continuity.connection_generation + 1
            );
            assert_eq!(
                resumed
                    .item_fence
                    .ok_or("resumed item fence")?
                    .connection_generation
                    .get(),
                resumed.continuity.connection_generation
            );

            {
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                let state = states
                    .get_mut(&runtime, actor, session)
                    .ok_or("resumed spell state")?;
                assert!(
                    state
                        .cooldowns
                        .spells
                        .get(spell)
                        .is_none_or(|due| *due <= owner.owner_now())
                );
                state.cooldowns.spells.insert(spell.into(), deadline);
            }
            let (status, reply) =
                exchange(owner, &mut resumed, next, COMMAND_TYPE_USE_INTENT, &wire).await?;
            assert_eq!(status, CommandStatus::DuplicateReplay);
            assert_eq!(
                decode_use_result(&reply).map_err(debug)?,
                UseDisposition::Committed
            );
            let old_intent = oteryn_protocol_oteryn::world_object::decode_use_intent_target(
                admitted.continuity.selected_capabilities.as_slice(),
                &wire,
            )
            .map_err(debug)?;
            let stale = owner
                .use_drome_cube(
                    actor,
                    crate::gameplay_transport::connection::UseCommand {
                        game_session_id: session,
                        command_id: resumed.continuity.next_command_id,
                        item_fence: admitted.item_fence,
                    },
                    old_intent,
                    None,
                )
                .await
                .map_err(|()| "stale potion source did not resolve to a refusal")?
                .ok_or("stale controller refusal")?;
            assert_eq!(stale.disposition, UseDisposition::Rejected);
            use_definition(owner, &mut resumed, index, AID, UseDisposition::Exhausted).await?;
            {
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                assert_eq!(
                    states
                        .get(&runtime, actor, session)
                        .ok_or("active spell state")?
                        .cooldowns
                        .spells
                        .get(spell),
                    Some(&deadline)
                );
            }
            assert_eq!(carried(h).await?, [(AID.to_owned(), 1)]);
            assert_eq!(h.count("game_character_concoction_effects").await?, 1);
            assert_eq!(h.count("game_item_use_records").await?, 3);
            Ok(())
        },
    )
}

async fn disconnect_after_commit(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    wire: &[u8],
) -> TestResult<AdmittedSession> {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::{
        ClientCommandValue, MessageType, decode_wire_envelope, encode_client_command,
    };

    ComposedFreshAdmission::lose_next_kooldown_ack();
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await };
    let driving = async move {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        let frame = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: admitted.continuity.next_command_id,
                command_type: COMMAND_TYPE_USE_INTENT,
                payload: wire,
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &frame).await?;
        while h.count("game_character_concoction_effects").await? == 0 {
            tokio::task::yield_now().await;
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    };
    let (end, result) = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::join!(Box::pin(serving), driving)
    })
    .await?;
    result?;
    match end {
        ConnectionEnd::AdmittedThenDisconnected(retained)
        | ConnectionEnd::AdmittedThenClosed(retained, _) => Ok(retained),
        ended => Err(format!("post-commit disconnect ended with {ended:?}").into()),
    }
}

async fn carried(h: &Harness) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT i.definition_production_key, i.quantity::bigint
         FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid ORDER BY 1",
    )
    .bind(id(41).as_slice())
    .fetch_all(&h.pool)
    .await?)
}

async fn use_definition(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    index: &ItemDefinitionIndex,
    key: &str,
    expected: UseDisposition,
) -> TestResult {
    let payload = definition_intent(index, key)?;
    let next = admitted.continuity.next_command_id;
    let (status, result) = if expected == UseDisposition::Committed {
        exchange_inventory(owner, admitted, next, COMMAND_TYPE_USE_INTENT, &payload).await?
    } else {
        exchange(owner, admitted, next, COMMAND_TYPE_USE_INTENT, &payload).await?
    };
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(decode_use_result(&result).map_err(debug)?, expected);
    Ok(())
}

fn definition_intent(index: &ItemDefinitionIndex, key: &str) -> TestResult<Vec<u8>> {
    let definition = index
        .definition_ref("Item", key, index.revision(key).ok_or("item revision")?)
        .ok_or("item definition")?;
    encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(definition),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(|error| debug(error).into())
}

fn run(
    name: &'static str,
    cubes: &'static [u8],
    scenario: impl for<'a, 'b, 'c, 'd> AsyncFnOnce(
        &'a Harness,
        &'a ComposedFreshAdmission<'b, 'c, 'd>,
        AdmittedSession,
        &'a ItemDefinitionIndex,
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    let Some(admin) = crate::bestiary_postgres_harness::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            crate::bestiary_postgres_harness::runtime()
                .map_err(debug)?
                .block_on(async {
                    reset();
                    let h = Harness::create_with_admission_seed(admin, "f_w09_cube", true, false)
                        .await?;
                    prepare_current_session(&h).await?;
                    let result = with_owner(&h, cubes, scenario).await;
                    let cleanup = h.cleanup().await;
                    result?;
                    cleanup?;
                    eprintln!("POSTGRES_CASE_COMPLETED {name}");
                    Ok(())
                })
                .map_err(|error: Box<dyn std::error::Error>| error.to_string())
        })?
        .join()
        .map_err(|_| format!("{name} panicked"))??;
    Ok(())
}

async fn with_owner(
    h: &Harness,
    cubes: &[u8],
    scenario: impl for<'a, 'b, 'c, 'd> AsyncFnOnce(
        &'a Harness,
        &'a ComposedFreshAdmission<'b, 'c, 'd>,
        AdmittedSession,
        &'a ItemDefinitionIndex,
    ) -> TestResult,
) -> TestResult {
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activation) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("active generation")?;
    let room = activation.qualified_room().clone();
    let pin = ChannelContentPin::from_activation(
        world,
        activation.activation_sequence(),
        activation.identity().server_artifact_digest(),
        activation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        room.map_revision_digest(),
        (0, 0, 0),
    );
    let deps = Dependencies::with_content(
        pin.clone(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.server_artifact_digest().as_slice())
        .bind(pin.client_artifact_digest().as_slice()).bind(pin.frame_binding_digest().as_slice())
        .execute(&h.pool).await?;
    let index = active
        .native_gameplay()
        .and_then(|native| native.item_index())
        .ok_or("item index")?;
    seed(h, index, cubes).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let recovery =
        super::house_transfer_fixtures::RecoverySource::start_on(&h.root, &h.node, None).await?;
    let mut owner = deps.owner(h, &authority);
    owner.evidence = &recovery.evidence;
    owner.active_generation = Some(active);
    let mut admitted = deps.admitted;
    let (current, _) =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?;
    admitted.item_fence =
        Some(crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 15, 381])
            .ok_or("item-use and duration capabilities")?;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
    }
    deps.initialize(&owner).await;
    super::journal_inventory::runtime_role(&h.root).await?;
    scenario(h, &owner, admitted, index).await
}

async fn seed(h: &Harness, index: &ItemDefinitionIndex, cubes: &[u8]) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    for (seed, key) in std::iter::once((70, "oteryn:item.tibia.i2854"))
        .chain(cubes.iter().map(|&seed| (seed, CUBE)))
    {
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($1,'hex')::uuid)")
            .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(key)
            .bind(index.revision(key).ok_or("seed revision")?).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($2,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
    for (ordinal, &seed) in (1_i64..).zip(cubes) {
        sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,encode($1,'hex')::uuid)")
            .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice()).bind(id(70).as_slice())
            .bind(ordinal).execute(&mut *tx).await?;
    }
    sqlx::raw_sql("CREATE TABLE f_w09_clock(at timestamptz NOT NULL); GRANT SELECT ON f_w09_clock TO oteryn_game_runtime,oteryn_game_control; INSERT INTO f_w09_clock VALUES(date_trunc('milliseconds',clock_timestamp())); CREATE OR REPLACE FUNCTION game_daily_effect_now() RETURNS timestamptz LANGUAGE sql VOLATILE AS $$ SELECT at FROM public.f_w09_clock $$")
        .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
