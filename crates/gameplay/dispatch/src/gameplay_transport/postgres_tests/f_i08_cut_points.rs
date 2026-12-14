//! Primal Bag weighted boundaries through encoded USE and durable inventory.
use super::fixture::{Harness, debug, id, run};
use super::item_craft_fixtures::exchange;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::{ComposedFreshAdmission, item_view::ItemKey};
use oteryn_gameplay_items::reward_bag::reward_bag_draw;
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;

const PRIMAL_BAG: &str = "oteryn:item.tibia.i39546";

// Crystal 201189f8 data/scripts/actions/items/reward_bags.lua:26-41,81-84
// supplies the order and count. Canary 47dfd51f, same path:26-41, supplies
// the weights (Crystal uses uniform selection).
const WEIGHTED_REWARDS: [(u32, u64); 14] = [
    (39147, 1_000),
    (39148, 1_000),
    (39177, 5_000),
    (39149, 1_000),
    (39150, 5_000),
    (39180, 5_000),
    (39151, 5_000),
    (39152, 5_000),
    (39183, 5_000),
    (39153, 5_000),
    (39154, 5_000),
    (39186, 5_000),
    (50149, 5_000),
    (50188, 1_000),
];
const TOTAL_WEIGHT: u64 = 54_000;

#[test]
fn primal_bag_use_mints_the_donor_reward_on_each_side_of_every_cut_point() -> TestResult {
    run_case(
        "primal_bag_use_mints_the_donor_reward_on_each_side_of_every_cut_point",
        test_cut_points,
    )
}

#[test]
fn primal_bag_rejects_an_unknown_handle_without_changing_inventory() -> TestResult {
    run_single(
        "primal_bag_rejects_an_unknown_handle_without_changing_inventory",
        Case::UnknownHandle,
    )
}

#[test]
fn primal_bag_on_offer_cannot_be_consumed() -> TestResult {
    run_single("primal_bag_on_offer_cannot_be_consumed", Case::Trade)
}

#[test]
fn primal_bag_cannot_be_consumed_while_dead() -> TestResult {
    run_single("primal_bag_cannot_be_consumed_while_dead", Case::Death)
}

#[test]
fn primal_bag_refuses_an_overweight_reward_with_room_in_the_backpack() -> TestResult {
    run_single(
        "primal_bag_refuses_an_overweight_reward_with_room_in_the_backpack",
        Case::Weight,
    )
}

#[test]
fn primal_bag_lost_commit_reply_replays_after_reconnect_with_one_mint() -> TestResult {
    run_single(
        "primal_bag_lost_commit_reply_replays_after_reconnect_with_one_mint",
        Case::LostReply,
    )
}

#[test]
fn primal_bag_replays_the_accepted_reply_lost_on_the_wire_without_a_second_mint() -> TestResult {
    run_single(
        "primal_bag_replays_the_accepted_reply_lost_on_the_wire_without_a_second_mint",
        Case::AcceptedReply,
    )
}

#[test]
fn primal_bag_blocked_writer_loses_authority_when_generation_advances() -> TestResult {
    run_single(
        "primal_bag_blocked_writer_loses_authority_when_generation_advances",
        Case::Takeover,
    )
}

#[derive(Clone, Copy)]
enum Case {
    CutPoint,
    UnknownHandle,
    Trade,
    Death,
    Weight,
    LostReply,
    AcceptedReply,
    Takeover,
}

fn run_single(name: &'static str, case: Case) -> TestResult {
    // Force the quiver for replay and the first donor result for refusal cases.
    let (roll, reward_id) = if matches!(case, Case::LostReply | Case::AcceptedReply) {
        (8_000, 39150)
    } else {
        (0, 39147)
    };
    run_case(name, move || {
        scenario(&PrimalContent::new()?, roll, reward_id, case)
    })
}

fn run_case(name: &str, scenario: impl FnOnce() -> TestResult + Send + 'static) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Primal Bag scenario thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn test_cut_points() -> TestResult {
    let content = PrimalContent::new()?;
    let mut lower = 0;
    for (reward_id, weight) in WEIGHTED_REWARDS {
        let upper = lower + weight;
        for roll in [lower, upper - 1] {
            scenario(&content, roll, reward_id, Case::CutPoint)
                .map_err(|error| format!("Primal Bag roll {roll}, reward {reward_id}: {error}"))?;
        }
        lower = upper;
    }
    assert_eq!(lower, TOTAL_WEIGHT);
    Ok(())
}

struct PrimalContent {
    world: crate::foundation::WorldId,
    room: crate::content::QualifiedNativeEntryRoom,
    spells: crate::spell::SpellBook,
    controller: crate::content::ContentActivationController,
    pin: crate::content::NativeEntryContentPin,
}

impl PrimalContent {
    fn new() -> TestResult<Self> {
        let Dependencies {
            admitted,
            room,
            spells,
            ..
        } = Dependencies::new()?;
        let world = admitted.world_id;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        Ok(Self {
            world,
            room,
            spells,
            controller,
            pin,
        })
    }
}

fn scenario(content: &PrimalContent, roll: u64, reward_id: u32, case: Case) -> TestResult {
    run(async |admin| {
        tokio::time::timeout(
            Duration::from_secs(60),
            exercise_case(admin, content, roll, reward_id, case),
        )
        .await?
    })
}

async fn exercise_case(
    admin: String,
    content: &PrimalContent,
    roll: u64,
    reward_id: u32,
    case: Case,
) -> TestResult {
    let harness =
        Harness::create_with_admission_seed(admin, "f_i08_cut_points", true, false).await?;
    super::reset();
    prepare_current_session(&harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let recovery = if matches!(case, Case::LostReply | Case::AcceptedReply) {
        Some(super::house_transfer_fixtures::RecoverySource::start(&harness).await?)
    } else {
        None
    };
    let mut deps = Dependencies::with_content(
        ChannelContentPin::test(content.world),
        content.room.clone(),
        content.spells.clone(),
    )?;
    let (controller, pin) = (&content.controller, &content.pin);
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
            let crate::content::ReferenceItemField::Known(physical) = &policy.semantics.physical
            else {
                return None;
            };
            Some(crate::map::facts::ItemDefinition {
                reference: reference(key)?,
                solid: policy.attributes.blocks_movement,
                blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                pickupable: physical.pickupable == crate::content::ReferenceItemField::Known(true),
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
    owner.active_generation = Some(active);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    owner.movement_cells = (&cells).into();
    deps.initialize(&owner).await;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?
            .0;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(pin.identity().server_artifact_digest().as_slice()).bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&harness.pool).await?;
    super::item_look_fixtures::seed_main_backpack(&harness, &[(PRIMAL_BAG, 1)]).await?;
    let mut admitted = deps.admitted;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18])
            .ok_or("reward bag offer selectable")?;

    let command_id = 1;
    let source = (0..2_000_000_u32)
        .find_map(|nonce| {
            let mut candidate = id(71);
            candidate[12..].copy_from_slice(&nonce.to_be_bytes());
            (reward_bag_draw(*fence.game_session_id.as_bytes(), command_id, candidate)
                % TOTAL_WEIGHT
                == roll)
                .then_some(candidate)
        })
        .ok_or("could not find a source instance for the exact roll")?;
    if source != id(71) {
        let mut tx = harness.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE game_item_instances SET item_instance_id=encode($2,'hex')::uuid WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(71).as_slice()).bind(source.as_slice()).execute(&mut *tx).await?;
        sqlx::query("UPDATE game_item_container_entries SET item_instance_id=encode($2,'hex')::uuid WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(71).as_slice()).bind(source.as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
    }
    let source_ref = reference(PRIMAL_BAG).ok_or("Primal Bag definition")?;
    let handle = if matches!(case, Case::UnknownHandle) {
        NonZeroU64::MAX
    } else {
        NonZeroU64::MIN
    };
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(handle),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    admitted.continuity.next_command_id = command_id;
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: Some(fence),
    };
    match case {
        Case::CutPoint => {
            let (_, disposition, _) =
                exchange(&owner, admitted, command_id, &payload, Some(source_ref)).await?;
            assert_eq!(disposition, UseDisposition::Committed, "roll {roll}");
        }
        Case::LostReply | Case::AcceptedReply => {
            let drop_accepted_reply = matches!(case, Case::AcceptedReply);
            let (lost, original) =
                exchange_lost_primal_reply(&owner, admitted, source_ref, drop_accepted_reply)
                    .await?;
            let command_ref = CommandRef::new(
                lost.game_session_id,
                CommandId::new(command_id).map_err(debug)?,
            );
            let ingress = &owner.states.command_ingress;
            assert_eq!(
                ingress.pending_reconciliation(command_ref),
                !drop_accepted_reply
            );
            assert_eq!(
                ingress.original_terminalized(command_ref),
                drop_accepted_reply
            );
            assert_eq!(bag_lifecycle(&harness, source).await?, (0, 2));
            let before = super::antidup::totals(&harness.pool).await?;
            super::e2e_eqp_wire::publish_loss(&owner, lost).await?;
            let use_kind = oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT;
            let replay = if drop_accepted_reply {
                let nonce = 81;
                let token = super::house_transfer_fixtures::RecoverySource::token(nonce)?;
                let mut last_applied = lost;
                last_applied.continuity.server_sequence = admitted.continuity.server_sequence;
                let (_, inventory, replay) = super::e2e_eqp_wire::signed_successor(
                    &harness.pool,
                    &owner,
                    last_applied,
                    (nonce, &token),
                    &super::e2e_eqp_wire::Replay {
                        ordinal: command_id,
                        kind: use_kind,
                        payload: &original,
                        target: None,
                    },
                )
                .await?;
                let [item] = inventory.entries.as_slice() else {
                    return Err("resumed inventory must expose only the reward".into());
                };
                assert_eq!(
                    item.item_definition_ref,
                    reference("oteryn:item.tibia.i39150").ok_or("quiver definition")?
                );
                assert_eq!(item.count.get(), 1);
                replay
            } else {
                super::item_mutation_receipt::resume_replay_command(
                    &owner,
                    lost,
                    command_ref,
                    use_kind,
                    &original,
                    admitted.continuity.server_sequence,
                )
                .await?
                .1
            };
            assert_eq!(
                oteryn_protocol_oteryn::world_object::decode_use_result(&replay).map_err(debug)?,
                UseDisposition::Committed,
            );
            assert_eq!(super::antidup::totals(&harness.pool).await?, before);
            let count: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i39150'"
                ).fetch_one(&harness.pool).await?;
            assert_eq!(count, 1);
            assert_eq!(craft_count(&harness).await?, 1);
        }
        Case::Takeover => {
            assert_generation_takeover(&owner, &harness, command, source, native).await?;
        }
        Case::UnknownHandle | Case::Trade | Case::Death | Case::Weight => {
            let before = super::antidup::totals(&harness.pool).await?;
            let (target, expected) = match case {
                Case::UnknownHandle => (None, UseDisposition::StaleState),
                Case::Trade => {
                    {
                        let runtime = owner.runtime.lock().await;
                        owner
                            .states
                            .player_trades
                            .fixture_open_offer(
                                &runtime,
                                admitted.game_session_id,
                                source,
                                owner.owner_now().get(),
                            )
                            .ok_or("trade offer")?;
                    }
                    assert!(owner.states.player_trades.open(admitted.game_session_id));
                    (Some(source_ref), UseDisposition::Rejected)
                }
                Case::Death => {
                    {
                        let runtime = owner.runtime.lock().await;
                        let mut states = owner.states.spell_states.lock().await;
                        let hit = states
                            .apply_creature_damage_native(
                                &runtime,
                                deps.actor,
                                admitted.game_session_id,
                                100_000,
                                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(
                                    owner.owner_now().get(),
                                ),
                            )
                            .ok_or("lethal creature hit")?;
                        assert_eq!(hit.damage.health_after, 0);
                        assert!(states.is_dead(deps.actor));
                    }
                    (Some(source_ref), UseDisposition::Rejected)
                }
                Case::Weight => {
                    set_weight_limit(&harness, native, reward_id).await?;
                    (Some(source_ref), UseDisposition::NotPossible)
                }
                _ => return Err("not a refusal case".into()),
            };
            let disposition = if matches!(case, Case::Death | Case::Trade) {
                owner
                    .use_item_completion(deps.actor, command, ItemKey::Instance(source))
                    .await
                    .ok_or("Primal Bag refusal outcome")?
                    .disposition
            } else {
                exchange(&owner, admitted, command_id, &payload, target)
                    .await?
                    .1
            };
            assert_eq!(disposition, expected);
            assert_bag_kept(&harness, source).await?;
            assert_eq!(craft_count(&harness).await?, 0);
            assert_eq!(super::antidup::totals(&harness.pool).await?, before);
        }
    }
    if matches!(case, Case::CutPoint | Case::LostReply | Case::AcceptedReply) {
        assert_eq!(bag_lifecycle(&harness, source).await?, (0, 2));
        let backpack = harness
            .root
            .read_character_backpack(&authority, fence.character_id)
            .await?
            .ok_or("durable backpack")?;
        let [reward] = backpack.entries.as_slice() else {
            return Err(format!(
                "expected one backpack entry, got {}",
                backpack.entries.len()
            )
            .into());
        };
        let expected_key = format!("oteryn:item.tibia.i{reward_id}");
        assert_eq!(
            reward.item.definition.production_key, expected_key,
            "roll {roll}"
        );
        assert_eq!(reward.item.quantity, 1, "roll {roll}");
        let children: i64 = sqlx::query_scalar(
            "SELECT (SELECT count(*) FROM game_item_nested_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid)
             + (SELECT count(*) FROM game_item_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid)",
        ).bind(reward.item.item_instance_id.as_slice()).fetch_one(&harness.pool).await?;
        assert_eq!(children, 0, "reward {reward_id} at roll {roll}");
    }
    drop(owner);
    drop(authority);
    drop(seal);
    harness.cleanup().await
}

async fn craft_count(harness: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_item_craft_records")
            .fetch_one(&harness.pool)
            .await?,
    )
}

async fn bag_lifecycle(harness: &Harness, source: [u8; 16]) -> TestResult<(i64, i16)> {
    Ok(sqlx::query_as(
        "SELECT quantity,lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(source.as_slice()).fetch_one(&harness.pool).await?)
}

async fn assert_bag_kept(harness: &Harness, source: [u8; 16]) -> TestResult {
    assert_eq!(bag_lifecycle(harness, source).await?, (1, 1));
    let placement: (Vec<u8>, i64) = sqlx::query_as(
        "SELECT uuid_send(parent_item_instance_id), placement_ordinal::bigint
         FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(source.as_slice())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(placement, (id(70).to_vec(), 1));
    Ok(())
}

async fn set_weight_limit(
    harness: &Harness,
    native: &crate::content::native_gameplay::NativeGameplayState,
    reward_id: u32,
) -> TestResult {
    use crate::durability::item_transfer::ItemWeightLookup;
    use crate::gameplay_transport::item_ref_admission::NativeItemWeights;

    let weights = NativeItemWeights(native);
    let weight = |key: &str| {
        weights
            .weight_of(&crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: key.into(),
                revision_ref: "definition-r1".into(),
            })
            .map_err(debug)
    };
    let reward_weight = weight(&format!("oteryn:item.tibia.i{reward_id}"))?;
    let backpack_weight = weight("oteryn:item.tibia.i2854")?;
    // The one reward fits the vacated slot. Put the limit one centi-ounce
    // below the post-conversion weight, which also covers an already laden player.
    let limit = u64::from(reward_weight) + u64::from(backpack_weight) - 1;
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_adm_g10_capacity (character_id,capacity_centi_ounces,build_occurrence_id)
        VALUES (encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)",
    )
    .bind(id(41).as_slice())
    .bind(i64::try_from(limit)?)
    .bind(id(79).as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn assert_generation_takeover(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    command: UseCommand,
    source: [u8; 16],
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult {
    use crate::durability::item_craft::{ItemCraftRequest, REWARD_BAG_INSTANCE_INTENT_TAG};
    use crate::gameplay_transport::item_ref_admission::NativeItemWeights;

    let fence = command.item_fence.ok_or("incumbent fence")?;
    owner
        .root
        .read_item_use_inventory(owner.character, owner.holder, fence)
        .await?;
    let before = super::antidup::totals(&harness.pool).await?;
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("spell lane")?;
    let content = NativeItemWeights(native).for_admission(owner);
    let request = ItemCraftRequest {
        command: CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).map_err(debug)?,
        ),
        source,
        tool: None,
        ingredient: None,
        gathering: None,
        enchanting: None,
        station: None,
        intent: [REWARD_BAG_INSTANCE_INTENT_TAG, source.as_slice()].concat(),
    };
    let mut takeover = harness.pool.begin().await?;
    let takeover_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *takeover)
        .await?;
    let updated = sqlx::query(
        "UPDATE game_durability_reconnect_sessions
        SET current_generation=current_generation+1
        WHERE game_session_id=encode($1,'hex')::uuid AND current_generation=$2::text::numeric",
    )
    .bind(command.game_session_id.as_bytes().as_slice())
    .bind(fence.connection_generation.get().to_string())
    .execute(&mut *takeover)
    .await?;
    assert_eq!(updated.rows_affected(), 1);

    // Commit the new generation only when the incumbent PostgreSQL transaction
    // is waiting on the admission relations before validating its original fence.
    let mut write = std::pin::pin!(owner.root.craft_item(
        &permit,
        owner.character,
        owner.holder,
        fence,
        request,
        native,
        &content,
        false,
    ));
    tokio::select! {
        early = &mut write => return Err(format!("craft completed before the session fence wait: {early:?}").into()),
        observed = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let blocked: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT FROM pg_stat_activity WHERE datname=current_database()
                        AND query LIKE 'LOCK TABLE %game_durability_reconnect_sessions%'
                        AND $1=ANY(pg_blocking_pids(pid)))",
                ).bind(takeover_pid).fetch_one(&harness.pool).await?;
                if blocked {
                    return Ok::<_, sqlx::Error>(());
                }
                tokio::task::yield_now().await;
            }
        }) => observed??,
    }
    takeover.commit().await?;
    assert_eq!(write.await?, Some(UseDisposition::Rejected));
    assert_bag_kept(harness, source).await?;
    assert_eq!(craft_count(harness).await?, 0);
    assert_eq!(super::antidup::totals(&harness.pool).await?, before);
    Ok(())
}

async fn exchange_lost_primal_reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    source_ref: NonZeroU32,
    drop_accepted_reply: bool,
) -> TestResult<(AdmittedSession, Vec<u8>)> {
    use super::e2e_eqp_wire::{
        assert_no_result, disconnected, read_inventory_snapshot, send_command,
    };
    use crate::gameplay_transport::connection::{IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::FAIL_FRAME_WRITE;
    use oteryn_protocol_oteryn::world_object::{COMMAND_TYPE_USE_INTENT, encode_use_item_intent};
    use tokio::io::AsyncWriteExt;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let serve = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
        let end = if drop_accepted_reply {
            FAIL_FRAME_WRITE.scope(is_committed_use_result, serve).await
        } else {
            crate::durability::item_craft::lose_item_craft_ack(serve).await
        };
        drop(server);
        end
    };
    let generation = admitted.continuity.connection_generation;
    let command_id = admitted.continuity.next_command_id;
    let driving = async {
        let inventory = read_inventory_snapshot(&mut client, generation).await?;
        let handle = inventory
            .entries
            .iter()
            .find(|item| item.item_definition_ref == source_ref)
            .ok_or("current Primal Bag handle")?
            .handle;
        let payload = encode_use_item_intent(handle);
        send_command(
            &mut client,
            generation,
            command_id,
            COMMAND_TYPE_USE_INTENT,
            &payload,
        )
        .await?;
        client.shutdown().await?;
        assert_no_result(&mut client, command_id).await?;
        Ok::<_, Box<dyn std::error::Error>>(payload)
    };
    let joined = super::fixture::join_two(serving, driving);
    let (end, payload) = tokio::select! {
        pair = joined => pair,
        result = super::item_craft_fixtures::maintain_ready(owner) => {
            result?;
            return Err("maintenance stopped while serving USE".into());
        }
    };
    Ok((disconnected(end, "initial Primal Bag USE")?, payload?))
}

fn is_committed_use_result(frame: &[u8]) -> bool {
    use oteryn_protocol_oteryn::{self as protocol, CommandStatus, MessageType};
    let Ok(envelope) = protocol::decode_wire_envelope(frame) else {
        return false;
    };
    envelope.message_type() == MessageType::CommandResult
        && protocol::decode_command_result(envelope.payload()).is_ok_and(|result| {
            result.status == CommandStatus::Accepted
                && protocol::world_object::decode_use_result(result.payload)
                    == Ok(UseDisposition::Committed)
        })
}
