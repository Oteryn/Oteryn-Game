use super::fixture::{Harness, debug, id, run};
use super::rust_lottery_fixtures::exchange;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use oteryn_gameplay_items::reward_bag::reward_bag_bounded_draw;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use std::num::NonZeroU64;

const REMOVER: &str = "oteryn:item.tibia.i9016";
const RUSTED_ARMOR: &str = "oteryn:item.tibia.i8894";
const FILLER: &str = "oteryn:item.tibia.i43872";
const JUBILEE: &str = "oteryn:item.tibia.i39704";

const TICKET: &str = "oteryn:item.tibia.i5957";

#[test]
fn f_w19e_lottery_winning_and_losing_rolls_match_wire_and_durable_prize() -> TestResult {
    run_cases(
        "f_w19e_lottery_winning_and_losing_rolls_match_wire_and_durable_prize",
        || {
            // Crystal 201189f8 data/scripts/actions/items/lottery_ticket.lua:3–9.
            // The wire fixture uses zero-based rolls, so roll 0 grants item 5958.
            for (draw, prize) in [(0, Some(5958)), (1, None), (97, None)] {
                scenario(Case::Lottery { draw, prize })?;
            }
            Ok(())
        },
    )
}

#[test]
fn f_w19e_rust_threshold_converts_or_breaks_armor_and_spends_one_remover() -> TestResult {
    run_cases(
        "f_w19e_rust_threshold_converts_or_breaks_armor_and_spends_one_remover",
        || {
            // Crystal 201189f8 data/scripts/actions/items/rust_remover.lua:2–6,77–86.
            // Heavily rusted armor succeeds through one-based roll 6994.
            scenario(Case::Rust {
                draw: 6993,
                prize: Some(3358),
            })?;
            scenario(Case::Rust {
                draw: 6994,
                prize: None,
            })
        },
    )
}

#[test]
fn f_w19e_wrong_rust_target_preserves_target_and_remover() -> TestResult {
    run_cases(
        "f_w19e_wrong_rust_target_preserves_target_and_remover",
        || scenario(Case::WrongRustTarget),
    )
}

#[test]
fn f_w19e_full_jubilee_prize_output_preserves_box_and_inventory() -> TestResult {
    run_cases(
        "f_w19e_full_jubilee_prize_output_preserves_box_and_inventory",
        || scenario(Case::Jubilee { full: true }),
    )
}

#[test]
fn f_w19e_jubilee_fences_stale_use_and_replays_exact_prizes_once() -> TestResult {
    run_cases(
        "f_w19e_jubilee_fences_stale_use_and_replays_exact_prizes_once",
        || scenario(Case::Jubilee { full: false }),
    )
}

#[test]
fn f_w19e_missing_remover_refuses_use_on_rusted_armor() -> TestResult {
    run_cases("f_w19e_missing_remover_refuses_use_on_rusted_armor", || {
        scenario(Case::MissingRemover)
    })
}

#[test]
fn f_w19e_jubilee_reconnect_recovers_unacknowledged_rewards_once() -> TestResult {
    run_cases(
        "f_w19e_jubilee_reconnect_recovers_unacknowledged_rewards_once",
        || scenario(Case::JubileeReconnect),
    )
}

fn run_cases(
    name: &'static str,
    cases: impl FnOnce() -> TestResult + Send + 'static,
) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            cases().map_err(|error| error.to_string())?;
            println!("POSTGRES_CASE_COMPLETED {name}");
            Ok::<_, String>(())
        })?
        .join()
        .map_err(|_| format!("{name} scenario panicked"))??;
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum Case {
    Lottery { draw: u64, prize: Option<u32> },
    Rust { draw: u64, prize: Option<u32> },
    WrongRustTarget,
    MissingRemover,
    JubileeReconnect,
    Jubilee { full: bool },
}

fn scenario(case: Case) -> TestResult {
    run(async |admin| {
        let harness =
            Harness::create_with_admission_seed(admin, "f_w19e_lottery", true, false).await?;
        super::reset();
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let recovery = if matches!(case, Case::JubileeReconnect) {
            Some(super::house_transfer_fixtures::RecoverySource::start(&harness).await?)
        } else {
            None
        };
        let mut deps = Dependencies::new()?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            );
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;
        let oven = "oteryn:item.tibia.i2535";
        let bag = "oteryn:item.tibia.i2854";
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (oven, reference(oven).ok_or("oven")?.get() - 1),
        );
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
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
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                let policy = native.item_policy(key, "definition-r1")?.record();
                let crate::content::ReferenceItemField::Known(physical) =
                    &policy.semantics.physical
                else {
                    return None;
                };
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key)?,
                    solid: policy.attributes.blocks_movement,
                    blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                    pickupable: physical.pickupable
                        == crate::content::ReferenceItemField::Known(true),
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let cells = map
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let content_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (6, 0, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            content_pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 6,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&harness, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        deps.initialize(&owner).await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
        let (key, target, entries) = match case {
            Case::Lottery { .. } => (TICKET, None, vec![(TICKET, 1)]),
            Case::Rust { .. } => (
                REMOVER,
                Some(RUSTED_ARMOR),
                vec![(REMOVER, 2), (RUSTED_ARMOR, 1)],
            ),
            Case::WrongRustTarget => (REMOVER, Some(FILLER), vec![(REMOVER, 2), (FILLER, 1)]),
            Case::MissingRemover => (REMOVER, Some(RUSTED_ARMOR), vec![(RUSTED_ARMOR, 1)]),
            Case::JubileeReconnect => (JUBILEE, None, vec![(JUBILEE, 1), (JUBILEE, 1)]),
            Case::Jubilee { full } => {
                let mut entries = vec![(JUBILEE, 1)];
                if full {
                    entries.extend(std::iter::repeat_n((FILLER, 1), 19));
                }
                (JUBILEE, None, entries)
            }
        };
        super::item_look_fixtures::seed_main_backpack(&harness, &entries).await?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
                .ok_or("offers")?;
        let command_id = 1;
        let (old, draw) = match case {
            Case::Lottery { draw, .. } => (id(71), Some((draw, 3, 98))),
            Case::Rust { draw, .. } => (id(72), Some((draw, 1, 10_000))),
            _ => (id(71), None),
        };
        let mut source = old;
        if let Some((draw, domain, upper)) = draw {
            source = (0_u32..250_000)
                .map(|nonce| {
                    let mut candidate = old;
                    candidate[12..].copy_from_slice(&nonce.to_be_bytes());
                    candidate
                })
                .find(|candidate| {
                    reward_bag_bounded_draw(
                        *fence.game_session_id.as_bytes(),
                        command_id,
                        *candidate,
                        domain,
                        upper,
                    ) == Some(draw)
                })
                .ok_or("item identity with requested roll")?;
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            for statement in [
                "UPDATE game_item_instances SET item_instance_id=encode($2,'hex')::uuid WHERE item_instance_id=encode($1,'hex')::uuid",
                "UPDATE game_item_container_entries SET item_instance_id=encode($2,'hex')::uuid WHERE item_instance_id=encode($1,'hex')::uuid",
            ] {
                assert_eq!(
                    sqlx::query(statement)
                        .bind(old.as_slice())
                        .bind(source.as_slice())
                        .execute(&mut *tx)
                        .await?
                        .rows_affected(),
                    1
                );
            }
            tx.commit().await?;
        }
        let intent = UseIntent {
            target: UseTarget::Item(if matches!(case, Case::MissingRemover) {
                NonZeroU64::MAX
            } else {
                NonZeroU64::MIN
            }),
            use_with: None,
            use_with_map_item: target.map(|_| MapUseTarget::Item(NonZeroU64::MIN)),
            use_with_position: None,
        };
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        let state = async || {
            let backpack = harness
                .root
                .read_character_backpack(&authority, fence.character_id)
                .await?
                .ok_or("backpack")?;
            let mut entries: Vec<_> = backpack
                .entries
                .iter()
                .map(|entry| {
                    (
                        entry.item.definition.production_key.clone(),
                        entry.item.quantity,
                    )
                })
                .collect();
            entries.sort_unstable();
            Ok::<_, Box<dyn std::error::Error>>(entries)
        };
        let counts = async || {
            sqlx::query_as::<_, (i64, i64)>(
                "SELECT (SELECT count(*) FROM game_item_consume_transform_records), (SELECT count(*) FROM game_item_craft_records)"
            ).fetch_one(&harness.pool).await
        };
        let jubilee_command = UseCommand {
            game_session_id: fence.game_session_id,
            command_id,
            item_fence: Some(fence),
        };
        let before = state().await?;
        if matches!(case, Case::Jubilee { full: false }) {
            let mut stale = fence;
            stale.connection_generation =
                crate::foundation::ConnectionGeneration::new(fence.connection_generation.get() + 1)
                    .map_err(debug)?;
            let result = owner
                .use_item_completion(
                    deps.actor,
                    UseCommand {
                        item_fence: Some(stale),
                        ..jubilee_command
                    },
                    crate::gameplay_transport::item_view::ItemKey::Instance(source),
                )
                .await
                .ok_or("stale jubilee outcome")?;
            assert_eq!(result.disposition, UseDisposition::Rejected);
            assert_eq!(counts().await?, (0, 0));
            assert_eq!(state().await?, before);
        }
        let disposition = match case {
            Case::MissingRemover => {
                super::item_craft_fixtures::exchange_carried(
                    &owner,
                    admitted,
                    command_id,
                    &payload,
                    None,
                    reference(RUSTED_ARMOR),
                )
                .await?
                .1
            }
            Case::JubileeReconnect => {
                use crate::gameplay_transport::connection::ControlLossResult;
                use crate::gameplay_transport::item_view::ItemKey;
                use oteryn_protocol_oteryn::world_object::{
                    COMMAND_TYPE_USE_INTENT, decode_use_result,
                };

                owner.root.await_ready().await?;
                let (stream, command) =
                    super::item_mutation_receipt::reserve(&owner, &admitted, &payload)?;
                let outcome = owner
                    .use_item_completion(deps.actor, jubilee_command, ItemKey::Instance(source))
                    .await
                    .ok_or("jubilee writer outcome")?;
                assert_eq!(outcome.disposition, UseDisposition::Committed);
                assert_eq!(counts().await?, (0, 1));
                // Leave the command reserved, as if the original transport vanished
                // before it could acknowledge the committed craft.
                drop(stream);
                assert_eq!(
                    owner
                        .lose_control_for_cause(admitted, std::time::Duration::ZERO, None)
                        .await,
                    ControlLossResult::Recorded
                );
                let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
                    &owner,
                    admitted,
                    command,
                    COMMAND_TYPE_USE_INTENT,
                    &payload,
                    admitted.continuity.server_sequence,
                )
                .await?;
                assert_eq!(
                    resumed.continuity.connection_generation,
                    fence.connection_generation.get() + 1
                );
                let after = state().await?;
                let stale = owner
                    .use_item_completion(
                        deps.actor,
                        UseCommand {
                            command_id: command_id + 1,
                            ..jubilee_command
                        },
                        ItemKey::Instance(id(72)),
                    )
                    .await
                    .ok_or("superseded jubilee outcome")?;
                assert_eq!(stale.disposition, UseDisposition::Rejected);
                assert_eq!(state().await?, after);
                decode_use_result(&replay).map_err(debug)?
            }
            Case::Lottery { .. } | Case::Rust { .. } => {
                let (disposition, frames) = capture_use(
                    &owner,
                    admitted,
                    intent,
                    reference(key).ok_or("published source definition")?,
                    target.and_then(reference),
                )
                .await?;
                if std::env::var_os("OTERYN_W19E_RECORD").is_some() {
                    if let Some(UseCapture {
                        before,
                        intent,
                        result,
                        after,
                    }) = frames
                    {
                        eprintln!(
                            "W19E_CAPTURE {case:?} {before:?} {intent:?} {result:?} {after:?}"
                        );
                    }
                }
                disposition
            }
            _ => {
                exchange(
                    &owner,
                    admitted,
                    command_id,
                    &payload,
                    reference(key),
                    target.and_then(reference),
                )
                .await?
                .1
            }
        };
        let expected_disposition = match case {
            Case::WrongRustTarget => UseDisposition::NothingToUse,
            Case::MissingRemover => UseDisposition::StaleState,
            Case::Jubilee { full: true } => UseDisposition::NoRoom,
            _ => UseDisposition::Committed,
        };
        assert_eq!(disposition, expected_disposition);
        if disposition != UseDisposition::Committed {
            assert_eq!(state().await?, before);
            assert_eq!(counts().await?, (0, 0));
        } else {
            let mut expected: Vec<(String, u32)> = match case {
                Case::Lottery { prize, .. } | Case::Rust { prize, .. } => prize
                    .into_iter()
                    .map(|id| (format!("oteryn:item.tibia.i{id}"), 1))
                    .collect::<Vec<_>>(),
                // Crystal 201189f8 data/scripts/actions/items/anniversary_reward_boxes.lua:2–10,65–70.
                Case::Jubilee { .. } | Case::JubileeReconnect => {
                    [37533, 37530, 37531, 37532, 37461, 37463, 37467, 37468]
                        .map(|id| (format!("oteryn:item.tibia.i{id}"), 1))
                        .to_vec()
                }
                Case::WrongRustTarget | Case::MissingRemover => {
                    return Err("invalid rust use committed".into());
                }
            };
            let (recipe, outputs): (String, serde_json::Value) =
                if matches!(case, Case::Jubilee { .. } | Case::JubileeReconnect) {
                    sqlx::query_as("SELECT recipe, outputs FROM game_item_craft_records")
                        .fetch_one(&harness.pool)
                        .await?
                } else {
                    sqlx::query_as(
                        "SELECT recipe, outputs FROM game_item_consume_transform_records",
                    )
                    .fetch_one(&harness.pool)
                    .await?
                };
            assert_eq!(
                recipe,
                match case {
                    Case::Lottery { .. } => "oteryn:lottery-ticket.v1",
                    Case::Rust { .. } => "oteryn:rust-remover.i8894.v1",
                    _ => "oteryn:reward-bag.event_39704",
                }
            );
            let outputs = outputs.as_array().ok_or("receipt output array")?;
            assert_eq!(outputs.len(), expected.len());
            for (recorded, (key, count)) in outputs.iter().zip(&expected) {
                assert_eq!(recorded["key"], key.as_str());
                assert_eq!(recorded["count"].as_u64(), Some(u64::from(*count)));
            }
            if matches!(case, Case::Rust { .. }) {
                expected.push((REMOVER.into(), 1));
            }
            if matches!(case, Case::JubileeReconnect) {
                expected.push((JUBILEE.into(), 1));
            }
            expected.sort_unstable();
            assert_eq!(state().await?, expected);
            let retired: (i64, i16) = sqlx::query_as("SELECT quantity,lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(source.as_slice()).fetch_one(&harness.pool).await?;
            assert_eq!(retired, (0, 2));
            if matches!(case, Case::Jubilee { .. }) {
                assert_eq!(counts().await?, (0, 1));
                let replay = owner
                    .use_item_completion(
                        deps.actor,
                        jubilee_command,
                        crate::gameplay_transport::item_view::ItemKey::Instance(source),
                    )
                    .await
                    .ok_or("jubilee replay outcome")?;
                assert_eq!(replay.disposition, UseDisposition::Committed);
                assert_eq!(counts().await?, (0, 1));
                assert_eq!(state().await?, expected);
            } else if matches!(case, Case::JubileeReconnect) {
                assert_eq!(counts().await?, (0, 1));
            } else {
                assert_eq!(counts().await?, (1, 0));
            }
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

struct UseCapture {
    // Inventory domain payloads are independent of the rest of the login snapshot.
    before: Vec<u8>,
    intent: Vec<u8>,
    result: Vec<u8>,
    after: Vec<u8>,
}

async fn capture_use(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    mut intent: UseIntent,
    source_ref: std::num::NonZeroU32,
    target_ref: Option<std::num::NonZeroU32>,
) -> TestResult<(UseDisposition, Option<UseCapture>)> {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::read_frame;
    use oteryn_protocol_oteryn::{self as wire, CommandStatus, MessageType, item_view};
    use tokio::io::AsyncWriteExt;

    if owner.root.has_ready_demand() {
        owner.root.maintain_ready_once().await.map_err(debug)?;
    }
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        let generation = admitted.continuity.connection_generation;
        let ordinal = admitted.continuity.next_command_id;
        let body = super::e2e_eqp_wire::read_snapshot_body(&mut client, generation).await?;
        let domains = wire::decode_snapshot_body(&body)?;
        let before = domains
            .iter()
            .find(|domain| domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY)
            .ok_or("snapshot inventory missing")?
            .payload;
        let inventory = item_view::decode_character_inventory(before).map_err(debug)?;
        let handle = |reference| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == reference)
                .map(|entry| entry.handle)
                .ok_or("live item handle")
        };
        intent.target = UseTarget::Item(handle(source_ref)?);
        intent.use_with_map_item = target_ref.map(handle).transpose()?.map(MapUseTarget::Item);
        let intent = encode_item_use_intent(&intent).map_err(debug)?;
        super::e2e_eqp_wire::send_command(
            &mut client,
            generation,
            ordinal,
            wire::world_object::COMMAND_TYPE_USE_INTENT,
            &intent,
        )
        .await?;
        let mut result = None;
        let mut after = None;
        loop {
            let frame = read_frame(&mut client).await?;
            let env = wire::decode_wire_envelope(&frame)?;
            match env.message_type() {
                MessageType::CommandResult => {
                    let reply = wire::decode_command_result(env.payload())?;
                    assert_eq!(reply.command_id, ordinal);
                    let disposition =
                        wire::world_object::decode_use_result(reply.payload).map_err(debug)?;
                    if disposition != UseDisposition::Committed {
                        client.shutdown().await?;
                        return Ok((disposition, None));
                    }
                    assert_eq!(reply.status, CommandStatus::Accepted);
                    result = Some(reply.payload.to_vec());
                }
                MessageType::StateDelta => {
                    let delta = wire::decode_state_delta(env.payload())?;
                    if delta.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                        after = Some(delta.payload.to_vec());
                    }
                }
                _ => {}
            }
            if result.is_some() && after.is_some() {
                break;
            }
        }
        client.shutdown().await?;
        Ok((
            UseDisposition::Committed,
            Some(UseCapture {
                before: before.to_vec(),
                intent,
                result: result.ok_or("USE result")?,
                after: after.ok_or("inventory delta")?,
            }),
        ))
    };
    let (ended, result): (_, TestResult<_>) =
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            tokio::select! {
                result = super::item_craft_fixtures::maintain_ready(owner) => {
                    result?;
                    Err::<_, Box<dyn std::error::Error>>("connection maintenance ended".into())
                }
                result = super::fixture::join_two(serving, driving) => Ok(result),
            }
        })
        .await??;
    assert!(matches!(ended, ConnectionEnd::AdmittedThenDisconnected(_)));
    result
}
