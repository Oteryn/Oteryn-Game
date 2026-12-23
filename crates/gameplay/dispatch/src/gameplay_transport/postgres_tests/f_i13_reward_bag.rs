use super::fixture::{Harness, debug, id, run};
use super::item_craft_fixtures::exchange;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::ability::creature_bite::CreatureBiteVitals;
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::num::NonZeroU64;

#[derive(Clone, Copy)]
enum Case {
    Targeted,
    StaleHandle,
    ReplacedGeneration,
    Dead,
    OfferedInTrade,
    Weight,
    RareReplay,
    MusicBoxEndpoints,
    Client,
    Rollback,
    BusyWriter,
}

#[test]
fn f_i13_targeted_christmas_present_preserves_inventory_and_mints_nothing() -> TestResult {
    run_case(
        Case::Targeted,
        "f_i13_targeted_christmas_present_preserves_inventory_and_mints_nothing",
    )
}

#[test]
fn f_i13_stale_present_handle_cannot_consume_the_live_bag() -> TestResult {
    run_case(
        Case::StaleHandle,
        "f_i13_stale_present_handle_cannot_consume_the_live_bag",
    )
}

#[test]
fn f_i13_replaced_connection_cannot_consume_a_multi_output_bundle() -> TestResult {
    run_case(
        Case::ReplacedGeneration,
        "f_i13_replaced_connection_cannot_consume_a_multi_output_bundle",
    )
}

#[test]
fn f_i13_dead_actor_cannot_open_a_carried_present() -> TestResult {
    run_case(Case::Dead, "f_i13_dead_actor_cannot_open_a_carried_present")
}

#[test]
fn f_i13_insufficient_weight_headroom_preserves_carried_present() -> TestResult {
    run_case(
        Case::Weight,
        "f_i13_insufficient_weight_headroom_preserves_carried_present",
    )
}

#[test]
fn f_i13_present_reserved_in_trade_cannot_be_opened() -> TestResult {
    run_case(
        Case::OfferedInTrade,
        "f_i13_present_reserved_in_trade_cannot_be_opened",
    )
}

#[test]
fn f_i13_lost_music_box_reply_reconnects_to_the_original_soft_boots() -> TestResult {
    run_case(
        Case::RareReplay,
        "f_i13_lost_music_box_reply_reconnects_to_the_original_soft_boots",
    )
}

#[test]
fn f_i13_interrupted_christmas_bundle_leaves_no_partial_outputs_or_receipt() -> TestResult {
    run_case(
        Case::Rollback,
        "f_i13_interrupted_christmas_bundle_leaves_no_partial_outputs_or_receipt",
    )
}

#[test]
fn f_i13_present_opened_while_the_holder_is_busy_waits_and_opens_once() -> TestResult {
    run_case(
        Case::BusyWriter,
        "f_i13_present_opened_while_the_holder_is_busy_waits_and_opens_once",
    )
}

#[test]
fn f_i13_music_box_mints_the_donor_weighted_boundary_rewards() -> TestResult {
    run_case(
        Case::MusicBoxEndpoints,
        "f_i13_music_box_mints_the_donor_weighted_boundary_rewards",
    )
}

#[test]
fn f_i13_client_use_reply_and_inventory_delta_settle_the_music_box_once() -> TestResult {
    run_case(
        Case::Client,
        "f_i13_client_use_reply_and_inventory_delta_settle_the_music_box_once",
    )
}

fn run_case(case: Case, name: &'static str) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let harness =
                    Harness::create_with_admission_seed(admin, "i13_reward_bag", true, false)
                        .await?;
                let result = exercise(&harness, case).await;
                harness.cleanup().await?;
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "I13 reward bag case panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

async fn exercise(harness: &Harness, case: Case) -> TestResult {
    let present = match case {
        Case::RareReplay | Case::MusicBoxEndpoints | Case::Client => "oteryn:item.tibia.i12045",
        _ => "oteryn:item.tibia.i6506",
    };

    super::reset();
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native item content")?;
    let index = native.item_index().ok_or("item index")?;
    let bag = "oteryn:item.tibia.i2854";
    let oven = "oteryn:item.tibia.i2535";
    let definition = |key: &str| index.definition_ref("Item", key, "definition-r1");
    let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
        (bag, definition(bag).ok_or("bag definition")?.get() - 1),
        (oven, definition(oven).ok_or("oven definition")?.get() - 1),
    );
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
    let map = crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: crate::map::overlay::TilePos {
                x: 6,
                y: 0,
                floor: -7,
            },
        },
        world,
        channel,
        |key| {
            let policy = native.item_policy(key, "definition-r1")?.record();
            let crate::content::ReferenceItemField::Known(physical) = &policy.semantics.physical
            else {
                return None;
            };
            Some(crate::map::facts::ItemDefinition {
                reference: definition(key)?,
                solid: policy.attributes.blocks_movement,
                blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                pickupable: physical.pickupable == crate::content::ReferenceItemField::Known(true),
                door: false,
            })
        },
    )
    .map_err(debug)?;
    let cells = map
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        pin.qualified_room(),
        &map,
        world,
        &cells,
    )?;
    let start = room.entry_start();
    let content_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice())
        .bind(pin.frame_binding().digest().as_slice())
        .execute(&harness.pool).await?;
    let deps = Dependencies::with_content(
        content_pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    deps.initialize(&owner).await;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;

    let mut admitted = deps.admitted;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
            .ok_or("targeted USE capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,)
    );

    let mut entries = vec![
        (present, 1);
        match case {
            Case::MusicBoxEndpoints => 4,
            Case::BusyWriter => 2,
            _ => 1,
        }
    ];
    if matches!(case, Case::Weight) {
        // Eight occupied slots plus the seven replacements fit in the backpack.
        // The heavy filler isolates the capacity-in-ounces guard.
        entries.extend(std::iter::repeat_n(("oteryn:item.tibia.i43872", 1), 7));
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let levelled = sqlx::query("UPDATE game_character_progression_state SET level=1 WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).execute(&mut *tx).await?;
        assert_eq!(levelled.rows_affected(), 1);
        tx.commit().await?;
    }
    super::item_look_fixtures::seed_main_backpack(harness, &entries).await?;
    let snapshot = async || {
        sqlx::query_as::<_, (String, i64, i16)>(
            "SELECT item_instance_id::text, quantity, lifecycle FROM game_item_instances ORDER BY item_instance_id",
        )
        .fetch_all(&harness.pool)
        .await
    };
    let command_id = admitted.continuity.next_command_id;
    let reference = index
        .definition_ref("Item", present, "definition-r1")
        .ok_or("source definition")?;
    let plain_use = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    match case {
        Case::RareReplay => {
            return rare_replay(harness, &owner, admitted, reference, &plain_use).await;
        }
        Case::MusicBoxEndpoints => return music_box_endpoints(harness, &owner, admitted).await,
        Case::Client => {
            seed_music_box_roll(harness, admitted, id(71), command_id, 7).await?;
            let reward = index
                .definition_ref("Item", "oteryn:item.tibia.i6529", "definition-r1")
                .ok_or("soft boots definition")?;
            client_use(&owner, admitted, reference, reward).await?;
            assert_eq!(receipt_counts(harness).await?, (1, 1));
            return Ok(());
        }
        _ => {}
    }
    let before = snapshot().await?;
    if matches!(case, Case::ReplacedGeneration) {
        let fence = admitted.item_fence.ok_or("old connection fence")?;
        super::set_receipt_replay_generation(
            &harness.pool,
            fence,
            fence.connection_generation.get() + 1,
        )
        .await?;
    }

    if matches!(case, Case::Rollback) {
        owner.root.maintain_ready_once().await.map_err(debug)?;
        sqlx::query("ALTER TABLE game_item_audit_outbox ADD CONSTRAINT i13_interrupt_receipt CHECK (false) NOT VALID")
            .execute(&harness.pool).await?;
        super::event_object_uncertainty::exchange_item_uncertain(
            &owner, admitted, &plain_use, reference,
        )
        .await?;
        assert_eq!(snapshot().await?, before);
        assert_eq!(receipt_counts(harness).await?, (0, 0));
        sqlx::query("ALTER TABLE game_item_audit_outbox DROP CONSTRAINT i13_interrupt_receipt")
            .execute(&harness.pool)
            .await?;
        owner.root.maintain_ready_once().await.map_err(debug)?;
        let result = owner
            .use_item_completion(
                deps.actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: command_id + 1,
                    item_fence: admitted.item_fence,
                },
                ItemKey::Instance(id(71)),
            )
            .await
            .ok_or("USE after interrupted commit")?;
        assert_eq!(result.disposition, UseDisposition::Committed);
        assert_eq!(receipt_counts(harness).await?, (1, 1));
        assert_eq!(snapshot().await?.len(), before.len() + 7);
        return Ok(());
    }
    if matches!(case, Case::BusyWriter) {
        use crate::gameplay_transport::item_craft::HOLD_EVENT_CRAFT_HOLDER;
        // The first present in a process loads one-time tables inside its command window.
        // Open one first, so that window measures only the wait for the holder.
        let (admitted, disposition, _) =
            exchange(&owner, admitted, command_id, &plain_use, Some(reference)).await?;
        assert_eq!(disposition, UseDisposition::Committed);
        assert_eq!(receipt_counts(harness).await?, (1, 1));
        let before = snapshot().await?;
        let command_id = admitted.continuity.next_command_id;
        let (disposition, held) = HOLD_EVENT_CRAFT_HOLDER
            .scope(Some(owner.root.clone()).into(), async {
                let reply =
                    exchange(&owner, admitted, command_id, &plain_use, Some(reference)).await?;
                let held = HOLD_EVENT_CRAFT_HOLDER.with(|root| root.borrow().is_none());
                Ok::<_, Box<dyn std::error::Error>>((reply.1, held))
            })
            .await?;
        assert!(held, "the present must reach its writer");
        assert_eq!(disposition, UseDisposition::Committed);
        assert_eq!(receipt_counts(harness).await?, (2, 2));
        assert_eq!(snapshot().await?.len(), before.len() + 7);
        return Ok(());
    }
    let disposition = match case {
        Case::Targeted | Case::StaleHandle => {
            let targeted = matches!(case, Case::Targeted);
            let payload = encode_item_use_intent(&UseIntent {
                target: UseTarget::Item(if targeted {
                    NonZeroU64::MIN
                } else {
                    NonZeroU64::MAX
                }),
                use_with: targeted.then_some(EntityRef {
                    identity: id(90),
                    generation: 1,
                }),
                use_with_map_item: None,
                use_with_position: None,
            })
            .map_err(debug)?;
            let source = if targeted {
                Some(
                    index
                        .definition_ref("Item", present, "definition-r1")
                        .ok_or("present definition")?,
                )
            } else {
                None
            };
            exchange(
                &owner,
                admitted,
                admitted.continuity.next_command_id,
                &payload,
                source,
            )
            .await?
            .1
        }
        _ => {
            if matches!(case, Case::Dead) {
                let mut runtime = deps.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                let now = crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                    owner.owner_now().get(),
                );
                let hit = states
                    .apply_creature_damage(
                        &mut runtime,
                        deps.actor,
                        admitted.game_session_id,
                        100_000,
                        now,
                    )
                    .ok_or("lethal damage")?;
                assert_eq!(hit.damage.health_after, 0);
                assert!(states.is_dead(deps.actor));
            }
            if matches!(case, Case::OfferedInTrade) {
                let runtime = deps.runtime.lock().await;
                owner
                    .states
                    .player_trades
                    .fixture_open_offer(
                        &runtime,
                        admitted.game_session_id,
                        id(71),
                        owner.owner_now().get(),
                    )
                    .ok_or("present offered in trade")?;
            }
            owner
                .use_item_completion(
                    deps.actor,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: admitted.continuity.next_command_id,
                        item_fence: admitted.item_fence,
                    },
                    ItemKey::Instance(id(71)),
                )
                .await
                .ok_or("present USE outcome")?
                .disposition
        }
    };
    let expected = match case {
        Case::StaleHandle => UseDisposition::StaleState,
        Case::Weight => UseDisposition::NotPossible,
        _ => UseDisposition::Rejected,
    };
    assert_eq!(disposition, expected);
    assert_eq!(snapshot().await?, before);
    assert_eq!(receipt_counts(harness).await?, (0, 0));
    Ok(())
}

async fn receipt_counts(harness: &Harness) -> TestResult<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_item_craft_records), (SELECT count(*) FROM game_item_audit_outbox)",
    )
    .fetch_one(&harness.pool)
    .await?)
}

async fn rare_replay(
    harness: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    reference: std::num::NonZeroU32,
    plain_use: &[u8],
) -> TestResult {
    use super::event_object_uncertainty::exchange_item_uncertain;
    use crate::durability::item_craft::lose_item_craft_ack;

    const BOOTS: &str = "oteryn:item.tibia.i6529";
    let command_id = admitted.continuity.next_command_id;
    // Crystal 201189f8 data/scripts/actions/items/surprise_music_box.lua:2–5,18–26.
    let source = seed_music_box_roll(harness, admitted, id(71), command_id, 7).await?;
    assert!(owner.root.maintain_ready_once().await.map_err(debug)?);
    let mut disconnected = lose_item_craft_ack(exchange_item_uncertain(
        owner, admitted, plain_use, reference,
    ))
    .await?;
    assert_eq!(receipt_counts(harness).await?, (1, 1));
    let minted = async || {
        sqlx::query_as::<_, (String, i64, i16)>(
            "SELECT item_instance_id::text,quantity,lifecycle FROM game_item_instances WHERE definition_production_key=$1",
        ).bind(BOOTS).fetch_all(&harness.pool).await
    };
    let first = minted().await?;
    let [(_, quantity, lifecycle)] = first.as_slice() else {
        return Err("expected one soft boots instance after the lost reply".into());
    };
    assert_eq!((*quantity, *lifecycle), (1, 1));
    let retired: (i64, i16) = sqlx::query_as(
        "SELECT quantity,lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(source.as_slice()).fetch_one(&harness.pool).await?;
    assert_eq!(retired, (0, 2));
    let ingress = &owner.states.command_ingress;
    assert!(!ingress.resumable(&disconnected));
    let (retained, wire, _) = ingress
        .pending_use_receipt(disconnected.game_session_id, disconnected.item_fence)
        .flatten()
        .ok_or("pending music-box USE receipt")?;
    assert_eq!(retained.command_id().get(), command_id);
    assert!(owner.root.maintain_ready_once().await.map_err(debug)?);
    owner
        .recover_pending_use_receipt(&disconnected)
        .await
        .ok_or("music-box recovery")?;
    ingress
        .recover_trade_continuity(&mut disconnected)
        .ok_or("recovered continuity")?;
    assert!(ingress.resumable(&disconnected));
    let (_, disposition, _) = exchange(owner, disconnected, command_id, &wire, None).await?;
    assert_eq!(disposition, UseDisposition::Committed);
    assert_eq!(minted().await?, first);
    assert_eq!(receipt_counts(harness).await?, (1, 1));
    Ok(())
}

async fn seed_music_box_roll(
    harness: &Harness,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    seeded: [u8; 16],
    command_id: u64,
    donor_roll: u64,
) -> TestResult<[u8; 16]> {
    use oteryn_gameplay_items::reward_bag::reward_bag_draw;

    let source = (1_u32..=4096)
        .map(|nonce| {
            let mut candidate = seeded;
            candidate[12..].copy_from_slice(&nonce.to_be_bytes());
            candidate
        })
        .find(|candidate| {
            let draw =
                reward_bag_draw(*admitted.game_session_id.as_bytes(), command_id, *candidate);
            event_roll(draw, 0, 100) == Some(donor_roll - 1)
        })
        .ok_or("donor roll for the seeded music box")?;
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for statement in [
        "UPDATE game_item_instances SET item_instance_id=encode($2,'hex')::uuid WHERE item_instance_id=encode($1,'hex')::uuid",
        "UPDATE game_item_container_entries SET item_instance_id=encode($2,'hex')::uuid WHERE item_instance_id=encode($1,'hex')::uuid",
    ] {
        let changed = sqlx::query(statement)
            .bind(seeded.as_slice())
            .bind(source.as_slice())
            .execute(&mut *tx)
            .await?;
        assert_eq!(changed.rows_affected(), 1);
    }
    tx.commit().await?;
    Ok(source)
}

async fn music_box_endpoints(
    harness: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult {
    // Crystal 201189f8 data/scripts/actions/items/surprise_music_box.lua:4–7,18–26.
    // The item factory creates base soft boots (6529) for the script's ID (3549).
    let endpoints = [(6, 11588, 1), (7, 6529, 1), (10, 6529, 1), (11, 3420, 1)];
    for (offset, (roll, item, count)) in (0_u8..).zip(endpoints) {
        let command_id = admitted.continuity.next_command_id + u64::from(offset);
        let source =
            seed_music_box_roll(harness, admitted, id(71 + offset), command_id, roll).await?;
        let result = owner
            .use_item_completion(
                admitted.runtime_actor.ok_or("actor")?,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id,
                    item_fence: admitted.item_fence,
                },
                ItemKey::Instance(source),
            )
            .await
            .ok_or("music box boundary outcome")?;
        assert_eq!(
            result.disposition,
            UseDisposition::Committed,
            "donor roll {roll}"
        );
        let outputs: serde_json::Value = sqlx::query_scalar(
            "SELECT outputs FROM game_item_craft_records WHERE source_item_instance_id=encode($1,'hex')::uuid",
        ).bind(source.as_slice()).fetch_one(&harness.pool).await?;
        let [output] = outputs.as_array().ok_or("outputs")?.as_slice() else {
            return Err("music box must issue exactly one output".into());
        };
        assert_eq!(
            output["key"],
            format!("oteryn:item.tibia.i{item}"),
            "donor roll {roll}"
        );
        assert_eq!(output["count"], count, "donor roll {roll}");
    }
    assert_eq!(receipt_counts(harness).await?, (4, 4));
    Ok(())
}

async fn client_use(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    source: std::num::NonZeroU32,
    reward: std::num::NonZeroU32,
) -> TestResult {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::{
        CommandStatus, MessageType, ServerAcceptedValue, decode_wire_envelope,
        encode_server_accepted,
    };
    use oteryn_session::{Admission, CLIENT_SUPPORTED_CAPABILITIES, Session};
    use std::time::Duration;

    use tokio::io::AsyncWriteExt;

    let (mut server, tap_server) = tokio::io::duplex(256 * 1024);
    let (tap_client, stream) = tokio::io::duplex(256 * 1024);
    let (mut server_read, mut server_write) = tokio::io::split(tap_server);
    let (mut client_read, mut client_write) = tokio::io::split(tap_client);
    let client_to_server = async {
        tokio::io::copy(&mut client_read, &mut server_write).await?;
        server_write.shutdown().await
    };
    let server_to_client = async {
        let mut frames = Vec::new();
        loop {
            match read_frame(&mut server_read).await {
                Ok(frame) => {
                    write_frame(&mut client_write, &frame).await?;
                    frames.push(frame);
                }
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                    return Ok(frames);
                }
                Err(error) => return Err(error),
            }
        }
    };
    let recording = async {
        let (_, frames) = tokio::try_join!(client_to_server, server_to_client)?;
        Ok::<_, Box<dyn std::error::Error>>(frames)
    };
    let serving = async {
        let bytes = read_frame(&mut server).await?;
        assert_eq!(
            decode_wire_envelope(&bytes)?.message_type(),
            MessageType::ClientBootstrap
        );
        let accepted = encode_server_accepted(&ServerAcceptedValue {
            game_session_id: admitted.game_session_id,
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
            connection_generation: admitted.continuity.connection_generation,
            current_server_sequence: admitted.continuity.server_sequence,
            next_command_id: admitted.continuity.next_command_id,
            schema_revision: 1,
            selected_capabilities: admitted.continuity.selected_capabilities.as_slice(),
        })?;
        write_frame(&mut server, &accepted).await?;
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        Ok::<_, Box<dyn std::error::Error>>(end)
    };
    let driving = async {
        let mut session = Session::admit(
            stream,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: oteryn_protocol_oteryn::CharacterId::decode(&id(41))
                    .map_err(debug)?,
                admission_material: b"committed fixture admission",
                client_build_id: "i13-reward-bag",
                supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(10),
            },
        )
        .await?;
        let [box_entry] = session
            .inventory()
            .ok_or("initial inventory")?
            .entries
            .as_slice()
        else {
            return Err("expected one admitted music box".into());
        };
        assert_eq!(
            (box_entry.item_definition_ref, box_entry.count.get()),
            (source, 1)
        );
        let handle = box_entry.handle;
        let result = session.use_item(handle).await?;
        assert_eq!(result.command_id, admitted.continuity.next_command_id);
        assert_eq!(result.status, CommandStatus::Accepted);
        assert_eq!(result.disposition, UseDisposition::Committed);
        while session
            .inventory()
            .is_some_and(|inventory| inventory.entries.iter().any(|entry| entry.handle == handle))
        {
            session.service_liveness(Duration::from_millis(20)).await?;
        }
        let [prize] = session
            .inventory()
            .ok_or("settled inventory")?
            .entries
            .as_slice()
        else {
            return Err("expected one prize in the settled inventory".into());
        };
        assert_eq!((prize.item_definition_ref, prize.count.get()), (reward, 1));
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, (), frames) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::select! {
            finished = async { tokio::try_join!(serving, driving, recording) } => finished,
            failed = super::item_craft_fixtures::maintain_ready(owner) => {
                failed?;
                Err("maintenance exited during client USE".into())
            }
        }
    })
    .await??;
    assert!(matches!(
        end,
        ConnectionEnd::AdmittedThenDisconnected(_) | ConnectionEnd::AdmittedThenControlLost(_)
    ));
    use oteryn_protocol_oteryn::item_view::STATE_DOMAIN_CHARACTER_INVENTORY;
    use oteryn_protocol_oteryn::{
        decode_command_result, decode_snapshot_chunk, decode_state_delta,
    };
    let mut inventory_snapshots = 0;
    let mut inventory_deltas = 0;
    let mut replies = 0;
    for frame in frames {
        let envelope = decode_wire_envelope(&frame)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                let (_, domains) = decode_snapshot_chunk(envelope.payload())?;
                inventory_snapshots += domains
                    .iter()
                    .filter(|domain| domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY)
                    .count();
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload())?;
                inventory_deltas +=
                    usize::from(delta.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY);
            }
            MessageType::CommandResult => {
                let result = decode_command_result(envelope.payload())?;
                assert_eq!(result.command_id, admitted.continuity.next_command_id);
                assert_eq!(result.status, CommandStatus::Accepted);
                replies += 1;
            }
            _ => {}
        }
    }
    assert_eq!((inventory_snapshots, inventory_deltas, replies), (1, 1, 1));
    Ok(())
}

// Reconstruct the fixture's selection stream independently of the reward selector.
// Out-of-range hashes are discarded before taking the remainder.
fn event_roll(seed: u64, pick: u32, upper: u64) -> Option<u64> {
    use sha2::{Digest, Sha256};

    let limit = u64::MAX - u64::MAX % upper;
    (0_u32..=u32::MAX).find_map(|counter| {
        let hash = Sha256::new()
            .chain_update(b"oteryn:event-bag-outcome:v1")
            .chain_update(seed.to_be_bytes())
            .chain_update(pick.to_be_bytes())
            .chain_update([0_u8])
            .chain_update(counter.to_be_bytes())
            .finalize();
        let value = u64::from_be_bytes(hash[..8].try_into().ok()?);
        (value < limit).then_some(value % upper)
    })
}
