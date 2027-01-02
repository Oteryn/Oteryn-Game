use super::antidup;
use super::{Dependencies, TestResult, fixture::join_two};

use crate::bestiary_postgres_harness::{self as fixture, CHANNEL, Harness, WORLD, debug, id};

use crate::durability::DurabilityRoot;
use crate::foundation::{ChannelId, ChannelRuntimeV1, CommandId, CommandRef, MessageType, WorldId};

use crate::gameplay_transport::{
    ROPE_HOLDER_REGISTRATIONS, RopeHolderRegistration, SeamRooms,
    capabilities::SelectedCapabilities,
    connection::{
        AdmittedSession, ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority,
        IDLE_LIVENESS, SessionContinuity, serve_admitted,
    },
    tcp_tls::{read_frame, write_frame},
};

use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_state_delta,
    decode_wire_envelope, encode_client_command, item_view,
    player_trade::{self as wire, Intent, ResultCode},
    world_spatial_entities::EntityRef,
};

use tokio::{io::AsyncWriteExt, sync::Mutex};

const TRADE_WRITE_LOCK: &str = "LOCK TABLE game_player_trade_receipts IN SHARE MODE";

pub(super) fn run_scenario(inspection: bool) -> TestResult {
    run_scenario_with_offer_contention(inspection, false)
}

pub(super) fn run_scenario_with_offer_contention(
    inspection: bool,
    offer_contention: bool,
) -> TestResult {
    run_scenario_with_read_priority(inspection, offer_contention, false, false, false)
}

pub(super) fn run_scenario_with_read_priority(
    inspection: bool,
    offer_contention: bool,
    read_priority: bool,
    contents: bool,
    check_capacity: bool,
) -> TestResult {
    run_trade_case(
        inspection,
        offer_contention,
        read_priority.then_some(ReadCase::Priority),
        contents,
        check_capacity,
        None,
    )
}

pub(super) fn run_suspended_capacity() -> TestResult {
    run_trade_case(
        false,
        false,
        None,
        false,
        true,
        Some(CapacityCase::Suspended),
    )
}

#[derive(Clone, Copy)]
pub(super) enum CapacityCase {
    Suspended,
    ConcurrentPickup,
    ConcurrentClockChange,
}

#[derive(Clone, Copy)]
enum ReadCase {
    Priority,
    AcceptDuringMovement,
    LookDuringMovement,
    RecoverAfterMovement,
    MissingPartner,
    StalePartnerFence,
}

pub(super) fn run_missing_partner() -> TestResult {
    run_trade_case(
        false,
        false,
        Some(ReadCase::MissingPartner),
        false,
        false,
        None,
    )
}

pub(super) fn run_accept_during_movement() -> TestResult {
    run_trade_case(
        false,
        false,
        Some(ReadCase::AcceptDuringMovement),
        false,
        false,
        None,
    )
}

pub(super) fn run_look_during_movement() -> TestResult {
    run_trade_case(
        false,
        false,
        Some(ReadCase::LookDuringMovement),
        false,
        false,
        None,
    )
}

pub(super) fn run_sight_with_stale_partner_fence() -> TestResult {
    run_trade_case(
        false,
        false,
        Some(ReadCase::StalePartnerFence),
        false,
        false,
        None,
    )
}

pub(super) fn run_recover_after_movement() -> TestResult {
    run_trade_case(
        false,
        false,
        Some(ReadCase::RecoverAfterMovement),
        false,
        false,
        None,
    )
}

pub(super) fn run_capacity_interleaving(case: CapacityCase) -> TestResult {
    run_trade_case(false, false, None, false, true, Some(case))
}

fn run_trade_case(
    inspection: bool,
    offer_contention: bool,
    read_priority: Option<ReadCase>,
    contents: bool,
    check_capacity: bool,
    capacity_case: Option<CapacityCase>,
) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    // The capacity variants poll the same composed trade future as the other cases.
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            fixture::runtime().map_err(debug)?.block_on(async move {
                let h = Harness::create(admin, "player_trade_wire", true)
                    .await
                    .map_err(debug)?;
                let result = scenario(
                    &h,
                    ScenarioParams {
                        inspection,
                        offer_contention,
                        read_priority,
                        contents,
                        check_capacity,
                        quest_hand_in: false,
                        capacity_case,
                        interrupt_commit: None,
                        client: None,
                    },
                )
                .await
                .map_err(|e| e.to_string());
                h.cleanup().await.map_err(debug)?;
                result
            })
        })?
        .join()
        .map_err(|_| "trade wire thread panicked")??;
    Ok(())
}

pub(super) fn run_quest_hand_in_trade() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            fixture::runtime().map_err(debug)?.block_on(async move {
                let h = Harness::create(admin, "player_trade_quest_wire", true)
                    .await
                    .map_err(debug)?;
                let result = scenario(
                    &h,
                    ScenarioParams {
                        inspection: false,
                        offer_contention: false,
                        read_priority: None,
                        contents: false,
                        check_capacity: false,
                        quest_hand_in: true,
                        capacity_case: None,
                        interrupt_commit: None,
                        client: None,
                    },
                )
                .await
                .map_err(|e| e.to_string());
                h.cleanup().await.map_err(debug)?;
                result
            })
        })?
        .join()
        .map_err(|_| "quest trade wire thread panicked")??;
    Ok(())
}

pub(super) fn run_antidup_trade(interrupt_commit: bool) -> TestResult {
    let admin = fixture::configured_admin().ok_or("anti-duplication PostgreSQL route")?;
    fixture::runtime().map_err(debug)?.block_on(async move {
        let h = Harness::create(admin, "antidup_trade", true)
            .await
            .map_err(debug)?;
        let result = scenario(
            &h,
            ScenarioParams {
                inspection: false,
                offer_contention: false,
                read_priority: None,
                contents: false,
                check_capacity: false,
                quest_hand_in: false,
                capacity_case: None,
                interrupt_commit: Some(interrupt_commit),
                client: None,
            },
        )
        .await;
        h.cleanup().await.map_err(debug)?;
        result
    })
}

pub(super) async fn seed_trade_backpack(
    pool: &sqlx::PgPool,
    character: [u8; 16],
    bag: u8,
    leaf: u8,
    key: &str,
    quantity: i64,
) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(character.as_slice()).execute(&mut *tx).await?;
    for (item, definition, quantity) in [(bag, "oteryn:item.tibia.i2854", 1), (leaf, key, quantity)]
    {
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',$4,1,encode($5,'hex')::uuid)")
            .bind(id(item).as_slice()).bind(id(WORLD).as_slice()).bind(definition).bind(quantity).bind(id(120).as_slice()).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(character.as_slice()).bind(id(bag).as_slice()).bind(id(WORLD).as_slice()).bind(id(bag+20).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_entries(character_id,world_id,parent_item_instance_id,item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($5,'hex')::uuid)")
        .bind(character.as_slice()).bind(id(WORLD).as_slice()).bind(id(bag).as_slice()).bind(id(leaf).as_slice()).bind(id(leaf+20).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

type ClientTradeDriver =
    for<'a> fn(
        &'a Harness,
        &'a crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
        [AdmittedSession; 2],
        [EntityRef; 2],
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = TestResult> + 'a>>;

pub(super) fn run_client(client: ClientTradeDriver) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "client-e2e-trade",
        256 << 20,
        move || {
            fixture::runtime().map_err(debug)?.block_on(async move {
                let h = Harness::create(admin, "client_e2e_trade", true)
                    .await
                    .map_err(debug)?;
                let result = Box::pin(scenario(
                    &h,
                    ScenarioParams {
                        client: Some(client),
                        ..Default::default()
                    },
                ))
                .await;
                h.cleanup().await.map_err(debug)?;
                result
            })
        },
    )
}

#[derive(Default)]
struct ScenarioParams {
    inspection: bool,
    offer_contention: bool,
    read_priority: Option<ReadCase>,
    contents: bool,
    check_capacity: bool,
    quest_hand_in: bool,
    capacity_case: Option<CapacityCase>,
    interrupt_commit: Option<bool>,
    client: Option<ClientTradeDriver>,
}

async fn scenario(h: &Harness, params: ScenarioParams) -> TestResult {
    let ScenarioParams {
        inspection,
        offer_contention,
        read_priority,
        contents,
        check_capacity,
        quest_hand_in,
        capacity_case,
        interrupt_commit,
        client,
    } = params;
    eprintln!("TRADE-WIRE-1: PostgreSQL harness started; two native Fresh admissions");
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    // Trade's bootstrap allocates character IDs at admission setup. Use an
    // unused Character on the first trader's Account, as in the one-character
    // qualification. The harness's legacy Character already has a session
    // without a session-use ledger, which Fresh checks before the Account fence.
    let contender = if interrupt_commit == Some(false) {
        Some(antidup::prepare_contender(&h.pool, id(101), id(63)).await?)
    } else {
        None
    };
    let mut currents = Vec::new();
    for (character, account, session) in [(60, 63, 70), (61, 64, 71)] {
        currents.push(
            crate::world_party_runtime_postgres_cases::committed_fresh_player(
                h, character, account, session, now,
            )
            .await?,
        );
    }

    seed_trade_backpack(
        &h.pool,
        *currents[0].commit().character_id().as_bytes(),
        90,
        91,
        if quest_hand_in {
            "oteryn:item.tibia.i7158"
        } else if contents {
            "oteryn:item.tibia.i2854"
        } else {
            "oteryn:item.tibia.i3607"
        },
        if quest_hand_in {
            100
        } else if contents {
            1
        } else {
            3
        },
    )
    .await?;
    seed_trade_backpack(
        &h.pool,
        *currents[1].commit().character_id().as_bytes(),
        92,
        93,
        if contents {
            "oteryn:item.tibia.i2854"
        } else {
            "oteryn:item.tibia.i3604"
        },
        if contents { 1 } else { 3 },
    )
    .await?;

    if quest_hand_in {
        // The carried inventory visits higher placement ordinals first. Offer the
        // full stack and keep a single fish behind it for the final exchange.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE game_item_container_entries SET placement_ordinal=2 WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(91).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i7158','definition-r1',1,1,encode($1,'hex')::uuid)")
            .bind(id(94).as_slice()).bind(id(WORLD).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_container_entries(character_id,world_id,parent_item_instance_id,item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($4,'hex')::uuid)")
            .bind(currents[0].commit().character_id().as_bytes().as_slice()).bind(id(WORLD).as_slice()).bind(id(90).as_slice()).bind(id(94).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
    }
    if contents {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        for root in [91u8, 93] {
            for (child, parent, key, quantity, ordinal) in [
                (root + 40, root, "oteryn:item.tibia.i2854", 1i64, 1i64),
                (root + 60, root + 40, "oteryn:item.tibia.i3607", 3, 2),
                (root + 80, root + 40, "oteryn:item.tibia.i2874", 1, 1),
            ] {
                sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',$4,1,encode($1,'hex')::uuid)")
                    .bind(id(child).as_slice()).bind(id(WORLD).as_slice()).bind(key).bind(quantity).execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,encode($1,'hex')::uuid)")
                    .bind(id(child).as_slice()).bind(id(WORLD).as_slice()).bind(id(parent).as_slice()).bind(ordinal).execute(&mut *tx).await?;
            }
            sqlx::query("INSERT INTO game_item_fluid_states SELECT item_instance_id,world_id,7,minted_transaction_id FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(root + 80).as_slice()).execute(&mut *tx).await?;
        }
        tx.commit().await?;
    }
    if inspection {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i3264','definition-r1',1,1,encode($1,'hex')::uuid)").bind(id(115).as_slice()).bind(id(WORLD).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,6,encode($3,'hex')::uuid,encode($3,'hex')::uuid)").bind(currents[1].commit().character_id().as_bytes().as_slice()).bind(id(WORLD).as_slice()).bind(id(115).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_imbuements(item_instance_id,slot,category,imbuement_key,imbuement_revision,tier,remaining_ms,applying_occurrence_id,applying_transaction_id) VALUES(encode($1,'hex')::uuid,0,0,'oteryn:imbuement.strike',$2,3,72000000,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
            .bind(id(115).as_slice()).bind(oteryn_gameplay_items::imbuement::IMBUEMENT_CATALOGUE_REVISION).bind(id(116).as_slice()).bind(id(117).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let recovery = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;

    for current in &currents {
        use crate::domain::progression::{FiniteProgressionPolicy, LevelThreshold};
        use crate::durability::character_progression::{
            CurrentCharacterGameplayFence, ProgressionInitializationRequest,
        };
        use oteryn_simulation_determinism::{ExactI64, RoundingMode};
        let item = crate::gameplay_transport::item_fence_of(*current).ok_or("item fence")?;
        let context = fixture::context();
        let fence = CurrentCharacterGameplayFence {
            character_id: item.character_id,
            game_session_id: item.game_session_id,
            connection_generation: item.connection_generation,
            character_lease_generation: item.character_lease_generation,
            runtime_scope: item.runtime_scope,
            scope_ownership_generation: item.scope_ownership_generation,
            expected_character_revision: crate::domain::CharacterRevision::new(1).map_err(debug)?,
        };
        h.root
            .initialize_character_progression(
                &recovery,
                &h.node,
                fence,
                ProgressionInitializationRequest {
                    context: context.clone(),
                    policy_revision: "policy-1".into(),
                    reward_revision: "reward-1".into(),
                    policy: FiniteProgressionPolicy {
                        context,
                        policy_revision: "policy-1".into(),
                        reward_revision: "reward-1".into(),
                        death_policy_revision: "death-1".into(),
                        declared_difference_revision: "declaration-1".into(),
                        thresholds: [
                            LevelThreshold {
                                level: 1,
                                minimum_experience: ExactI64::new(0),
                            },
                            LevelThreshold {
                                level: 2,
                                minimum_experience: ExactI64::new(100),
                            },
                        ],
                        terminal_exclusive_experience: ExactI64::new(200),
                        death_loss_numerator: 1,
                        death_loss_denominator: 10,
                        death_loss_rounding: RoundingMode::Floor,
                    },
                },
            )
            .await
            .map_err(debug)?;
    }
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    // The build writer requires the same content revision as the durable fixture roots.
    // The native NPC placement owner and the small entry room both use floor zero.
    let source = (!quest_hand_in).then_some(
        include_bytes!(
            "../../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )
        .as_slice(),
    );
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_source(
            world,
            "content-1",
            source,
        )?;
    let active = controller.active().ok_or("active")?;
    let frame_digest = pin.frame_binding().digest();
    let room = pin.qualified_room().clone();
    let (mut channel_pin, _, _, _) = pin.into_channel_parts();
    let bundle = if matches!(capacity_case, Some(CapacityCase::ConcurrentPickup)) {
        use crate::map::boot::{BootPins, boot, tests as bundle_fixture};
        let index = active
            .native_gameplay()
            .and_then(|n| n.item_index())
            .ok_or("item index")?;
        let bag = "oteryn:item.tibia.i2854";
        let coin = "oteryn:item.tibia.i3031";
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let (bytes, pins) = bundle_fixture::bundle_with_item_ids(
            (bag, reference(bag).ok_or("bag")?.get() - 1),
            (coin, reference(coin).ok_or("coin")?.get() - 1),
        );
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let map = boot(
            &bytes,
            &BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: crate::map::overlay::TilePos {
                    x: 7,
                    y: 0,
                    floor: -7,
                },
            },
            world,
            channel,
            |key| {
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key)?,
                    solid: Some(key == bag),
                    blocks_projectile: false,
                    pickupable: key == coin,
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        channel_pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
            world,
            1,
            active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(),
            frame_digest,
            map.map_revision_digest(),
            (7, 0, 7),
        );
        Some(map)
    } else {
        None
    };
    let cells = bundle
        .as_ref()
        .map(|map| map.movement_cells(room.movement_cells()))
        .transpose()
        .map_err(debug)?;
    let deps = Dependencies::with_content(
        channel_pin.clone(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        1,
        1,
        "runtime-scope-assignment:1",
        5,
        channel_pin,
    )
    .map_err(debug)?;
    let mut admitted = Vec::new();
    for (i, current) in currents.iter().enumerate() {
        let session = current.current_game_session_id();
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        admitted.push(AdmittedSession {
            game_session_id: session,
            world_id: world,
            channel_id: channel,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: Some(ControllerBinding {
                account_id: id(63 + u8::try_from(i)?),
                transport: current.current_transport().ok_or("native transport")?,
            }),
            continuity: SessionContinuity::FRESH,
            item_fence: crate::gameplay_transport::item_fence_of(*current),
        });
    }
    let targets: Vec<_> = runtime
        .visible_entities()
        .players
        .iter()
        .map(|p| EntityRef {
            identity: p.actor.placement_identity(),
            generation: p.generation,
        })
        .collect();
    let fish_npc = if quest_hand_in {
        use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
        let position = runtime
            .read_actor_position(admitted[0].runtime_actor.ok_or("actor")?)
            .map_err(debug)?
            .position();
        runtime
            .place_npcs(
                &NpcPlacementTable {
                    npcs: vec![NpcPlacements {
                        key: "oteryn:npc.sinatuki".into(),
                        placements: vec![NpcPlacement {
                            x: u16::try_from(position.x + 1)?,
                            y: u16::try_from(position.y)?,
                            floor: i8::try_from(-position.floor)?,
                            direction: MovementFacing::West,
                        }],
                    }],
                },
                |_| true,
                true,
            )
            .map_err(debug)?;
        Some(
            runtime
                .visible_entities()
                .npcs
                .into_iter()
                .find(|npc| runtime.npc_key(npc.actor) == Some("oteryn:npc.sinatuki"))
                .map(|npc| EntityRef {
                    identity: npc.actor.placement_identity(),
                    generation: npc.generation,
                })
                .ok_or("Sinatuki placement")?,
        )
    } else {
        None
    };
    let runtime = Mutex::new(runtime);
    // The fish exchange belongs to a Premium quest.
    let premium = if quest_hand_in {
        Some(super::qengine_endgame_stories_fixtures::current_premium_of(&h.root, id(63)).await?)
    } else {
        None
    };
    let mut owner = crate::gameplay_transport::composed_test_owner::ComposedTestOwner { root: &h.root, character: &recovery, holder: &h.node, evidence: &deps.evidence, world_id: world, channel_id: channel,
        required_capabilities: crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(&[], currents[0].current_runtime_scope(), 1, "policy-1", crate::gameplay_transport::world_required_capabilities::offered_for_scope(false, Some(active))).map_err(debug)?,
        runtime: &runtime, room: &deps.room, door: &deps.door, spells: &deps.spells, achievements: &deps.achievements, imported_charms: &deps.charms }.build();
    owner.premium_coordinator = premium.as_ref();
    owner.active_generation = Some(active);
    if let Some(cells) = &cells {
        owner.movement_cells = cells.into();
    } else {
        owner.rooms = SeamRooms::new(Some(&deps.room), Some(&deps.room));
    }
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(WORLD).as_slice()).bind(id(CHANNEL).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(WORLD).as_slice()).bind(id(CHANNEL).as_slice()).bind(active.identity().server_artifact_digest().as_slice()).bind(active.identity().client_artifact_digest().as_slice()).bind(frame_digest.as_slice()).execute(&h.pool).await?;
    if quest_hand_in {
        use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
        let catalogue =
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        for (track, value) in [
            (
                "oteryn:quest-progress/quest/u8_0/barbarian_test/questline",
                8i64,
            ),
            (
                "oteryn:quest-progress/quest/u8_0/the_ice_islands/questline",
                20,
            ),
        ] {
            let quest = &catalogue
                .catalogue()
                .track(track)
                .ok_or("prerequisite")?
                .quest;
            let hash = catalogue
                .catalogue()
                .definition_hash(quest)
                .ok_or("prerequisite pin")?;
            sqlx::query("INSERT INTO game_character_quest_states(character_id,quest_key,pinned_content_revision,definition_hash,started_character_revision,committed_character_revision)
                         SELECT character_id,$2,'content-1',$3,2,2 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid ON CONFLICT (character_id,quest_key) DO NOTHING")
                .bind(currents[0].commit().character_id().as_bytes().as_slice()).bind(quest).bind(hash.as_slice()).execute(&mut *tx).await?;
            let insert = sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision)
                         SELECT character_id,$2,$3,$4,2 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid ON CONFLICT (character_id,track_key) DO UPDATE SET value=EXCLUDED.value")
                .bind(currents[0].commit().character_id().as_bytes().as_slice()).bind(track).bind(quest).bind(value).execute(&mut *tx).await?;
            assert_eq!(insert.rows_affected(), 1, "seed {track}");
        }
        tx.commit().await?;
        owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.catalogue().clone()));
        let model = NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?
        .service_model_for_project()
        .map_err(debug)?;
        owner.states.chat.install_npc_talk(std::sync::Arc::new(
            crate::gameplay_transport::npc_talk::NpcTalkBook::from_model(&model),
        ));
    }
    if offer_contention {
        use crate::gameplay_transport::player_trade::{CheckError, preflight::read_retry};
        let held = read_retry(&h.root, async || {
            crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())
                .map_err(CheckError::from)
        })
        .await
        .map_err(debug)?;
        assert!(
            !owner.ensure_source_map_initialized().await,
            "the held root must prevent the initial map commit"
        );
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    }
    // The idempotent map initialization can retry within its entry budget.
    // Drop the budget's FIFO ticket at completion so it cannot reserve the
    // returned holder against either peer's JOIN.
    let initialized = crate::gameplay_transport::AdmissionRetryBudget::for_root(
        &admitted[0].game_session_id,
        &h.root,
    )
    .retry_until(async || owner.ensure_source_map_initialized().await)
    .await;
    assert!(initialized, "real source-map initialization");
    assert!(
        !h.root.has_holder_waiter(),
        "map initialization must release its FIFO ticket"
    );
    let check_container_preview = client.is_none()
        && !quest_hand_in
        && !contents
        && !check_capacity
        && !inspection
        && !offer_contention
        && read_priority.is_none();
    for a in &mut admitted {
        owner.admit_loop_training(a).await;
        assert_eq!(a.first_entry, FirstEntryOutcome::Positioned);
        a.continuity.selected_capabilities = SelectedCapabilities::select(
            if contents || check_capacity || check_container_preview || quest_hand_in {
                crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES
            } else {
                owner.offered_capabilities()
            },
            if contents {
                &[3, 4, 6, 12, 14, 21, 60, 61, 132, 501, 590]
            } else if check_capacity {
                &[4, 6, 21, 60, 508]
            } else if quest_hand_in {
                &[
                    oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1,
                    4,
                    6,
                    21,
                    60,
                ]
            } else if inspection {
                &[4, 6, 21, 60, 132]
            } else if check_container_preview {
                &[4, 6, 21, 37, 60, 62, 601]
            } else if client.is_some() {
                &[4, 6, 60]
            } else {
                &[4, 6, 21, 60]
            },
        )
        .ok_or("selected")?;
        assert!(a.continuity.selected_capabilities.contains(60));
        if contents {
            assert!(
                [12, 14, 61, 501]
                    .iter()
                    .all(|&id| a.continuity.selected_capabilities.contains(id))
            );
        }
    }

    if quest_hand_in {
        assert!(
            admitted[0]
                .continuity
                .selected_capabilities
                .command_selected(
                    oteryn_protocol_oteryn::npc_service::COMMAND_TYPE_NPC_TALK_INTENT,
                )
        );
        owner.admit_premium(id(63), admitted[0].game_session_id);
        owner.admit_quest_session(&admitted[0]).await;
    }

    if let Some(case @ (CapacityCase::ConcurrentPickup | CapacityCase::ConcurrentClockChange)) =
        capacity_case
    {
        // Separate fixture holders isolate the Channel lock from the production
        // root's single-holder admission policy.
        let reader = DurabilityRoot::connect_test_runtime(&h.database.url)?;
        reader.await_ready().await?;
        let reader_authority = reader
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut observer = crate::gameplay_transport::composed_test_owner::ComposedTestOwner {
            root: &reader,
            character: &reader_authority,
            holder: &h.node,
            evidence: &deps.evidence,
            world_id: world,
            channel_id: channel,
            required_capabilities: owner.required_capabilities.clone(),
            runtime: &runtime,
            room: &deps.room,
            door: &deps.door,
            spells: &deps.spells,
            achievements: &deps.achievements,
            imported_charms: &deps.charms,
        }
        .build();
        observer.active_generation = Some(active);
        observer.states = owner.states.clone();
        return super::capacity_refresh_fixture::interleave(h, &observer, &owner, &admitted, case)
            .await;
    }
    let suspended = matches!(capacity_case, Some(CapacityCase::Suspended));
    let checkpoint = if suspended {
        Some(super::suspended_capacity_fixture::prepare(&h.pool, &owner, admitted[1], true).await?)
    } else {
        None
    };
    if let Some(case) = read_priority {
        return read_priority_case(h, &owner, &admitted, &targets, case).await;
    }

    if let Some(drive) = client {
        let admitted = admitted.try_into().map_err(|_| "two admitted traders")?;
        let targets = targets.try_into().map_err(|_| "two visible traders")?;
        return drive(h, &owner, admitted, targets).await;
    }

    let (mut server_a, client_a) = tokio::io::duplex(1 << 20);
    let (mut server_b, client_b) = tokio::io::duplex(1 << 20);
    let (start_b, ready_b) = tokio::sync::oneshot::channel();
    let owner_ref = &owner;
    let a_admitted = admitted[0];
    let b_admitted = admitted[1];
    let (registrations, mut holder_waits) = tokio::sync::mpsc::unbounded_channel();
    // Match the listener's holder owner per connection. Polled on one
    // fixture thread, these peers would otherwise share the lane's no-wait guard.
    let serving = join_two(
        DurabilityRoot::with_holder_owner(
            ROPE_HOLDER_REGISTRATIONS.scope(registrations, async move {
                serve_admitted(&mut server_a, a_admitted, owner_ref, IDLE_LIVENESS).await
            }),
        ),
        DurabilityRoot::with_holder_owner(async move {
            ready_b.await.ok()?;
            Some(serve_admitted(&mut server_b, b_admitted, owner_ref, IDLE_LIVENESS).await)
        }),
    );
    let driving = async {
        let mut a = Peer::open(client_a).await?;
        a.details = contents;
        let a_cap = if check_capacity {
            Some(
                tokio::time::timeout(std::time::Duration::from_secs(7), a.capacity())
                    .await
                    .map_err(|_| "initial capacity for peer A")??,
            )
        } else {
            None
        };
        start_b.send(()).map_err(|_| "start second session")?;
        let mut b = Peer::open(client_b).await?;
        b.details = contents;
        let capacity = if let Some(a_cap) = a_cap {
            let b_cap = tokio::time::timeout(std::time::Duration::from_secs(7), b.capacity())
                .await
                .map_err(|_| "initial capacity for peer B")??;
            Some((
                a_cap,
                b_cap,
                tokio::time::Instant::now() + std::time::Duration::from_secs(4),
            ))
        } else {
            None
        };

        let custody = || async {
            sqlx::query_as::<_, (i64, i64)>(
                "SELECT (SELECT coalesce(sum(quantity), 0)::bigint FROM game_item_instances
                         WHERE item_instance_id=encode($1,'hex')::uuid AND lifecycle=1),
                        (SELECT coalesce(sum(quantity), 0)::bigint FROM game_item_instances
                         WHERE definition_production_key='oteryn:item.tibia.i7290' AND lifecycle=1)",
            ).bind(id(91).as_slice()).fetch_one(&h.pool).await
        };
        if quest_hand_in {
            assert_eq!(custody().await?, (100, 0), "starting custody");
        }
        let offer_a = Intent::Offer {
            partner: targets[1],
            item: 2,
        };
        let offer_b = Intent::Offer {
            partner: targets[0],
            item: 2,
        };
        let offered = if offer_contention {
            use crate::gameplay_transport::player_trade::{CheckError, preflight::read_retry};
            let held = read_retry(&h.root, async || {
                crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())
                    .map_err(CheckError::from)
            })
            .await
            .map_err(debug)?;
            // Both peers have received SnapshotCommit. Discard earlier
            // registrations and require the offer to be pending at the wait.
            while holder_waits.try_recv().is_ok() {}
            let command = CommandRef::new(
                a_admitted.game_session_id,
                CommandId::new(a.next).map_err(debug)?,
            );
            let mut offer = std::pin::pin!(a.trade(offer_a));
            loop {
                tokio::select! {
                    registration = holder_waits.recv() => {
                        let registration = registration.ok_or("offer holder registration channel closed")?;
                        if registration == RopeHolderRegistration::Inner
                            && owner.states.command_ingress.pending(command)
                        {
                            break;
                        }
                    }
                    result = &mut offer => {
                        return Err(format!("trade offer returned before waiting for the holder: {result:?}").into());
                    }
                }
            }
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            offer.await?
        } else {
            a.trade(offer_a).await?
        };
        assert_eq!(offered, ResultCode::Offered.payload());
        if check_container_preview {
            use oteryn_protocol_oteryn::container_batch::{COMMAND_TYPE_STASH_CONTAINER, Request};
            let payload = Request::Preview {
                source: std::num::NonZeroU64::MIN,
                recursive: true,
            }
            .encode();
            let reply = a
                .send(a.next, COMMAND_TYPE_STASH_CONTAINER, &payload)
                .await?;
            a.next += 1;
            assert_eq!(reply, (CommandStatus::Rejected, Vec::new()));
            assert!(
                owner.states.player_trades.open(admitted[0].game_session_id),
                "a rejected container preview must leave the live trade open"
            );
        }
        if let Some(npc) = fish_npc {
            use oteryn_protocol_oteryn::npc_service::{
                self as npc_wire, NpcIntentDisposition, NpcTalkIntent,
            };
            let talk = |text: &str| {
                npc_wire::encode_npc_talk_intent(&NpcTalkIntent {
                    npc_actor: npc,
                    text: text.into(),
                })
                .map_err(debug)
            };
            let greeting = a
                .command(npc_wire::COMMAND_TYPE_NPC_TALK_INTENT, &talk("hi")?)
                .await?;
            assert_eq!(
                npc_wire::decode_npc_intent_result(&greeting).map_err(debug)?,
                NpcIntentDisposition::Ok
            );
            let session = admitted[0].game_session_id;
            // The prerequisites were stored behind the owner, which keeps its own copy.
            owner.refresh_quest_session(session, false).await;
            assert!(owner.states.player_trades.open(session));
            let payload = talk("nupi")?;
            let (status, result) = a
                .send(a.next, npc_wire::COMMAND_TYPE_NPC_TALK_INTENT, &payload)
                .await?;
            a.next += 1;
            assert_eq!(
                npc_wire::decode_npc_intent_result(&result).map_err(debug)?,
                NpcIntentDisposition::Rejected,
                "the eligible hand-in must refuse the open trade"
            );
            assert_eq!(status, CommandStatus::Rejected);
            assert_eq!(custody().await?, (100, 0));
            if owner.states.player_trades.open(session) {
                assert_eq!(
                    b.trade(Intent::Cancel).await?,
                    ResultCode::Cancelled.payload()
                );
            }
            assert!(!owner.states.player_trades.open(session));
            // The first hand-in consumes the reserved stack, the second earns the reward.
            let clock = &owner.states.test_owner_time;
            clock.store(
                owner.owner_now().get() + 1,
                std::sync::atomic::Ordering::Relaxed,
            );
            for given in 1..=2 {
                clock.fetch_add(
                    oteryn_gameplay_npc::npc_command::RATE_WINDOW_MICROS + 1,
                    std::sync::atomic::Ordering::Relaxed,
                );
                let result = a
                    .command(npc_wire::COMMAND_TYPE_NPC_TALK_INTENT, &payload)
                    .await?;
                assert_eq!(
                    npc_wire::decode_npc_intent_result(&result).map_err(debug)?,
                    NpcIntentDisposition::Ok
                );
                if given == 1 {
                    assert_eq!(custody().await?, (0, 0));
                }
            }
            assert_eq!(
                custody().await?,
                (0, 5),
                "the same hand-in commits with the trade closed"
            );
            a.close().await?;
            b.close().await?;
            return Ok(());
        }
        let (_, first, _) = owner
            .trade_observation(admitted[1].game_session_id)
            .await
            .ok_or("partner offer state")?;
        assert!(first.counter.is_none());
        assert!(first.message.ends_with(" wants to trade with you."));
        assert_eq!(b.trade(offer_b).await?, ResultCode::Offered.payload());
        let (_, state, _) = owner
            .trade_observation(admitted[0].game_session_id)
            .await
            .ok_or("ready")?;
        assert_eq!(state.phase, 2);
        assert!(state.message.is_empty());
        assert!(state.own.is_some() && state.counter.is_some());
        let trade_id = state.trade_id.ok_or("trade id")?;
        if let Some((a_cap, b_cap, deadline)) = capacity {
            if !suspended {
                assert!(b_cap.free > a_cap.free, "B starts with the lighter offer");
            }
            let accepted_b = b.trade(Intent::Accept { trade_id }).await?;
            assert_eq!(accepted_b, ResultCode::Accepted.payload());
            if let Some(checkpoint) = checkpoint {
                owner.seed_pending_imbuement_for_test(admitted[1].game_session_id, checkpoint);
                assert_eq!(
                    a.trade(Intent::Accept { trade_id }).await?,
                    ResultCode::NoRoom.payload()
                );
                a.close().await?;
                b.close().await?;
                return Ok(());
            }
            assert_eq!(
                a.trade(Intent::Accept { trade_id }).await?,
                ResultCode::Completed.payload()
            );
            let after = tokio::time::timeout_at(deadline, b.capacity())
                .await
                .map_err(|_| "peer B capacity after completed trade")??;
            assert_eq!(after.capacity, b_cap.capacity);
            assert_eq!(
                after.capacity - after.free,
                a_cap.capacity - a_cap.free,
                "the receiving peer's Cap must reflect the heavier offer",
            );
            a.close().await?;
            b.close().await?;
            return Ok::<_, Box<dyn std::error::Error>>(());
        }
        if contents {
            assert!(
                first.contents[1].is_empty(),
                "counter tree stays undisclosed"
            );
            assert_eq!(state.contents.each_ref().map(Vec::len), [4, 4]);
            assert_eq!(
                state.contents[0]
                    .iter()
                    .map(|node| node.parent)
                    .collect::<Vec<_>>(),
                vec![None, Some(0), Some(1), Some(1)]
            );
            a.trade_state(&state).await?;
            let (_, partner_state, _) = owner
                .trade_observation(admitted[1].game_session_id)
                .await
                .ok_or("partner ready")?;
            b.trade_state(&partner_state).await?;
            for peer in [&a, &b] {
                let received = wire::decode_state_negotiated(
                    peer.last_trade.as_deref().ok_or("ready trade bytes")?,
                    true,
                    true,
                )
                .map_err(debug)?;
                assert_eq!(
                    received
                        .own
                        .and_then(|offer| offer.appearance_id)
                        .map(|id| id.get()),
                    Some(2854)
                );
                assert_eq!(
                    received
                        .counter
                        .and_then(|offer| offer.appearance_id)
                        .map(|id| id.get()),
                    Some(2854)
                );
                assert_eq!(
                    received
                        .contents
                        .each_ref()
                        .map(|tree| tree[3].item.appearance_id.map(|id| id.get())),
                    [Some(2874), Some(2874)],
                );
                assert_eq!(
                    received
                        .contents
                        .each_ref()
                        .map(|tree| tree[3].item.sub_type),
                    [7, 7],
                );
            }
            let payload = oteryn_protocol_oteryn::inspection::encode_request(
                oteryn_protocol_oteryn::inspection::Request::Trade {
                    counter: true,
                    index: 2,
                },
            )
            .map_err(debug)?;
            let result = a.command(153, &payload).await?;
            let reply = oteryn_protocol_oteryn::inspection::decode_reply(&result).map_err(debug)?;
            assert_eq!(reply.status, 1);
            assert_eq!(reply.items[0].count, 3);
            assert!(!reply.items[0].name.is_empty());
        }

        if inspection {
            use oteryn_protocol_oteryn::inspection::{self as inspect, Request};
            let reply = a
                .command(
                    inspect::COMMAND_TYPE_INSPECTION,
                    &inspect::encode_request(Request::Player(targets[1])).map_err(debug)?,
                )
                .await?;
            assert_eq!(inspect::decode_reply(&reply).map_err(debug)?.status, 6);
            let reply = a
                .command(
                    inspect::COMMAND_TYPE_INSPECTION,
                    &inspect::encode_request(Request::Permission {
                        action: 1,
                        target: Some(targets[1]),
                    })
                    .map_err(debug)?,
                )
                .await?;
            assert_eq!(inspect::decode_reply(&reply).map_err(debug)?.status, 7);
            let reply = b
                .command(
                    inspect::COMMAND_TYPE_INSPECTION,
                    &inspect::encode_request(Request::Permission {
                        action: 6,
                        target: None,
                    })
                    .map_err(debug)?,
                )
                .await?;
            assert_eq!(
                inspect::decode_reply(&reply).map_err(debug)?.requests,
                vec![targets[0]]
            );
            for (action, expected) in [(2, 1), (3, 6), (4, 1), (5, 6)] {
                let target = if action <= 3 { Some(targets[0]) } else { None };
                let reply = b
                    .command(
                        inspect::COMMAND_TYPE_INSPECTION,
                        &inspect::encode_request(Request::Permission { action, target })
                            .map_err(debug)?,
                    )
                    .await?;
                assert_eq!(inspect::decode_reply(&reply).map_err(debug)?.status, 8);
                // Keep the overlapping peer refresh. A granted read may need a
                // fresh command after its detached snapshot becomes unavailable.
                let (refreshed, inspected) = join_two(
                    owner.refresh_staff(b_admitted),
                    a.inspect(Request::Player(targets[1]), expected == 1),
                )
                .await;
                assert!(refreshed);
                let inspected = inspected?;
                assert_eq!(
                    inspected.status, expected,
                    "permission action {action}: {inspected:?}"
                );
                if expected == 1 {
                    assert_eq!(inspected.items.len(), 2);
                    assert_eq!(inspected.items[1].slot, 10);
                    assert!(
                        inspected.items[0]
                            .attributes
                            .iter()
                            .any(|(label, value)| label == "Imbuement Slot 1"
                                && value.contains("Powerful Strike")
                                && value.contains("20:00h"))
                    );
                    assert!(
                        inspected.items[0]
                            .attributes
                            .contains(&("Attack".into(), "14".into()))
                    );
                }
            }
            {
                use crate::gameplay_transport::{
                    HOLDER_RETRY_FLOOR, HOLDER_TICKET_REGISTERED, fixture_checkout,
                    player_trade::{CheckError, preflight::read_retry},
                };
                use std::sync::Arc;

                // The peers' periodic staff refresh can own the lane even when
                // the runtime and spell-state mutexes are free. Establish the
                // preconditions together before deliberately borrowing the holder.
                let checkout = read_retry(&h.root, async || {
                    h.root
                        .without_holder_reservation(async {
                            while owner.spell_lane.try_observe_read_fence().is_none()
                                || owner.runtime.try_lock().is_err()
                                || owner.states.spell_states.try_lock().is_err()
                                || owner.door.try_lock().is_err()
                            {
                                tokio::time::sleep(HOLDER_RETRY_FLOOR).await;
                            }
                        })
                        .await;
                    fixture_checkout(h.root.checkout_semantic_pass()).map_err(CheckError::from)
                });
                let held = tokio::time::timeout(crate::durability::ROOT_RECOVERY_WINDOW, checkout)
                    .await
                    .map_err(|_| "trade inspection preconditions did not become ready")?
                    .map_err(debug)?;
                let registered = Arc::new(tokio::sync::Notify::new());
                let mut read = std::pin::pin!(DurabilityRoot::with_holder_owner(
                    HOLDER_TICKET_REGISTERED.scope(
                        Arc::clone(&registered),
                        owner.inspection_trade_item(a_admitted, a.next, true, 0),
                    ),
                ));
                // Poll the reader before its notification so the current-thread
                // peers cannot take another turn between registration and the check.
                tokio::task::unconstrained(async {
                    tokio::select! {
                        biased;
                        result = &mut read => {
                            Err(format!("busy holder must wait, not hide the current offer: {result:?}"))
                        }
                        () = registered.notified() => Ok(()),
                    }
                }).await?;
                assert!(
                    owner.spell_lane.try_observe_read_fence().is_some(),
                    "the trade reader must release its live turn before waiting for the holder"
                );
                held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                let (instance, definition, count) = read
                    .await
                    .ok_or("current counteroffer after holder return")?;
                assert_eq!(instance, id(93));
                assert_eq!(definition.production_key, "oteryn:item.tibia.i3604");
                assert_eq!(count, 3);
            }
            for (counter, index, expected) in [(false, 0, 1), (true, 0, 1), (true, 1, 2)] {
                // A peer refresh can own the shared holder while this read begins.
                // For a valid leaf, wait for the current offer to be readable.
                let (refresh, reply) = super::fixture::join_two(
                    owner.refresh_staff(b_admitted),
                    a.inspect(Request::Trade { counter, index }, expected == 1),
                )
                .await;
                assert!(refresh, "trade inspection peer refresh");
                let reply = reply?;
                assert_eq!(
                    reply.status, expected,
                    "counter={counter} index={index}: {reply:?}"
                );
                if expected == 1 {
                    assert_eq!(reply.items[0].count, 3);
                    assert!(reply.items[0].attributes.iter().any(|(k, _)| k == "Weight"));
                }
            }
            // This new mechanic case ends after its read-only assertions. The original
            // player_trade_postgres test runs every swap/replay/cancellation assertion below.
            a.close().await?;
            b.close().await?;
            return Ok::<_, Box<dyn std::error::Error>>(());
        }

        // Move the partner two cells on Y while the dialog is open. Look must use
        // current authoritative positions, not the positions when offers were made.
        let partner = admitted[1].runtime_actor.ok_or("partner actor")?;
        {
            let mut runtime = runtime.lock().await;
            let observer = runtime
                .read_actor_position(admitted[0].runtime_actor.ok_or("observer actor")?)
                .map_err(debug)?
                .position();
            assert_eq!(
                runtime
                    .read_actor_position(partner)
                    .map_err(debug)?
                    .position(),
                observer
            );
            for _ in 0..2 {
                let p = runtime.read_actor_position(partner).map_err(debug)?;
                runtime
                    .borrow_movement_position()
                    .commit_cardinal(
                        p,
                        crate::foundation::MovementLocalPosition {
                            y: p.position().y + 1,
                            ..p.position()
                        },
                    )
                    .map_err(debug)?;
            }
        }
        for (peer, session) in [
            (&mut a, admitted[0].game_session_id),
            (&mut b, admitted[1].game_session_id),
        ] {
            assert_eq!(
                peer.trade(Intent::Look {
                    trade_id,
                    counter_offer: false,
                })
                .await?,
                ResultCode::Offered.payload()
            );
            let own = owner.trade_observation(session).await.ok_or("own look")?.1;
            assert!(
                own.look.contains(" oz."),
                "own offer shows near-only weight"
            );
            peer.trade_state(&own).await?;
        }
        assert_eq!(
            a.trade(Intent::Look {
                trade_id,
                counter_offer: true
            })
            .await?,
            ResultCode::Offered.payload()
        );
        assert_eq!(
            b.trade(Intent::Look {
                trade_id,
                counter_offer: true
            })
            .await?,
            ResultCode::Offered.payload()
        );
        let looked_a = owner
            .trade_observation(admitted[0].game_session_id)
            .await
            .ok_or("own inspection")?
            .1;
        let looked_b = owner
            .trade_observation(admitted[1].game_session_id)
            .await
            .ok_or("partner inspection")?
            .1;
        assert!(!looked_a.look.is_empty() && !looked_b.look.is_empty());
        assert!(
            !looked_a.look.contains(" oz.") && !looked_b.look.contains(" oz."),
            "counter offers at distance two hide near-only weight"
        );
        a.trade_state(&looked_a).await?;
        b.trade_state(&looked_b).await?;
        for _ in 0..2 {
            let mut runtime = runtime.lock().await;
            let p = runtime.read_actor_position(partner).map_err(debug)?;
            runtime
                .borrow_movement_position()
                .commit_cardinal(
                    p,
                    crate::foundation::MovementLocalPosition {
                        y: p.position().y - 1,
                        ..p.position()
                    },
                )
                .map_err(debug)?;
        }
        let accept = async {
            let (a, b) = join_two(
                a.trade(Intent::Accept { trade_id }),
                b.trade(Intent::Accept { trade_id }),
            )
            .await;
            Ok((a?, b?))
        };
        let (accepted_a, accepted_b) = if let Some(request) = &contender {
            antidup::with_competing_session(&h.pool, request, TRADE_WRITE_LOCK, accept).await?
        } else {
            accept.await?
        };
        assert!(
            (accepted_a == ResultCode::Accepted.payload()
                && accepted_b == ResultCode::Completed.payload())
                || (accepted_b == ResultCode::Accepted.payload()
                    && accepted_a == ResultCode::Completed.payload())
        );
        let completing_peer = if accepted_a == ResultCode::Completed.payload() {
            &mut a
        } else {
            &mut b
        };
        let replay = completing_peer
            .send(completing_peer.next - 1, 78, &[0xff])
            .await?;
        assert_eq!(replay.0, CommandStatus::DuplicateReplay);
        assert_eq!(replay.1, ResultCode::Completed.payload());
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("index")?;
        let expected_a = index
            .definition_ref(
                "Item",
                if contents {
                    "oteryn:item.tibia.i2854"
                } else {
                    "oteryn:item.tibia.i3604"
                },
                "definition-r1",
            )
            .ok_or("a item")?;
        let expected_b = index
            .definition_ref(
                "Item",
                if contents {
                    "oteryn:item.tibia.i2854"
                } else {
                    "oteryn:item.tibia.i3607"
                },
                "definition-r1",
            )
            .ok_or("b item")?;
        a.inventory(expected_a).await?;
        b.inventory(expected_b).await?;
        let owners: Vec<(Vec<u8>,Vec<u8>)> = sqlx::query_as("SELECT uuid_send(item_instance_id),uuid_send(character_id) FROM game_item_container_entries WHERE item_instance_id IN(encode($1,'hex')::uuid,encode($2,'hex')::uuid) ORDER BY item_instance_id")
            .bind(id(91).as_slice()).bind(id(93).as_slice()).fetch_all(&h.pool).await?;
        assert_eq!(
            owners,
            vec![
                (
                    id(91).to_vec(),
                    currents[1].commit().character_id().as_bytes().to_vec()
                ),
                (
                    id(93).to_vec(),
                    currents[0].commit().character_id().as_bytes().to_vec()
                )
            ]
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_player_trades")
                .fetch_one(&h.pool)
                .await?,
            1
        );
        if interrupt_commit.is_some() {
            a.close().await?;
            b.close().await?;
            return Ok(());
        }
        // A fresh dialog uses the new inventory handle. Cancellation works from either side.
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let handle_a = a.last_inventory.as_ref().ok_or("a inventory")?.entries[0]
            .handle
            .get();
        let handle_b = b.last_inventory.as_ref().ok_or("b inventory")?.entries[0]
            .handle
            .get();
        let offer_a = Intent::Offer {
            partner: targets[1],
            item: handle_a,
        };
        let offer_b = Intent::Offer {
            partner: targets[0],
            item: handle_b,
        };
        for cancel_by_a in [true, false] {
            assert_eq!(a.trade(offer_a).await?, ResultCode::Offered.payload());
            assert!(
                owner
                    .trade_observation(admitted[0].game_session_id)
                    .await
                    .ok_or("fresh offer")?
                    .1
                    .message
                    .is_empty()
            );
            assert_eq!(
                if cancel_by_a {
                    a.trade(Intent::Cancel).await?
                } else {
                    b.trade(Intent::Cancel).await?
                },
                ResultCode::Cancelled.payload()
            );
        }
        assert_eq!(a.trade(offer_a).await?, ResultCode::Offered.payload());
        assert_eq!(b.trade(offer_b).await?, ResultCode::Offered.payload());
        let pair = owner
            .trade_observation(admitted[0].game_session_id)
            .await
            .ok_or("pair")?
            .1
            .trade_id
            .ok_or("pair id")?;
        assert_eq!(
            a.trade(Intent::Accept { trade_id: pair }).await?,
            ResultCode::Accepted.payload()
        );
        // The accepted rule cancels a changed offer, retiring both accepts and the old id.
        assert_eq!(b.trade(offer_b).await?, ResultCode::Stale.payload());
        assert_eq!(
            a.trade(Intent::Accept { trade_id: pair }).await?,
            ResultCode::Stale.payload()
        );
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        assert_eq!(a.trade(offer_a).await?, ResultCode::Offered.payload());
        assert_eq!(
            owner
                .trade_observation(admitted[0].game_session_id)
                .await
                .ok_or("reserved move source")?
                .1
                .phase,
            1
        );
        let payload = item_view::encode_item_move_intent(&item_view::ItemMoveIntent {
            source: std::num::NonZeroU64::new(handle_a).ok_or("handle")?,
            destination: item_view::ItemMoveDestination::MainBackpack,
        })
        .map_err(debug)?;
        let move_result = a.command(9, &payload).await?;
        assert_ne!(
            item_view::decode_item_move_result(&move_result).map_err(debug)?,
            item_view::ItemMoveOutcome::Moved
        );
        assert_eq!(a.trade(offer_a).await?, ResultCode::Offered.payload());
        if contents {
            let bag = std::num::NonZeroU64::new(handle_a).ok_or("offered bag")?;
            let nested = a.open_container(bag).await?;
            let leaf = a.open_container(nested).await?;
            let mut payload = item_view::encode_item_move_intent(&item_view::ItemMoveIntent {
                source: leaf,
                destination: item_view::ItemMoveDestination::MainBackpack,
            })
            .map_err(debug)?;
            // Command 9 field 6: split one unit from the offered bag's nested stack.
            payload.extend([0x30, 1]);
            let result = a.command(9, &payload).await?;
            assert_eq!(
                item_view::decode_item_move_result(&result).map_err(debug)?,
                item_view::ItemMoveOutcome::Rejected
            );
            let quantity: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(153).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(quantity, 3, "offered descendant stack cannot be split");
            assert_eq!(a.trade(offer_a).await?, ResultCode::Offered.payload());
        }
        let payload = oteryn_protocol_oteryn::world_object::encode_item_use_intent(
            &oteryn_protocol_oteryn::world_object::UseIntent {
                target: oteryn_protocol_oteryn::world_object::UseTarget::Item(
                    std::num::NonZeroU64::new(handle_a).ok_or("offered handle")?,
                ),
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            },
        )
        .map_err(debug)?;
        let used = a.send(a.next, 2, &payload).await?;
        a.next += 1;
        assert_eq!(used.0, CommandStatus::Rejected);
        assert_eq!(
            oteryn_protocol_oteryn::world_object::decode_use_result(&used.1).map_err(debug)?,
            oteryn_protocol_oteryn::world_object::UseDisposition::Rejected
        );
        assert_eq!(a.trade(offer_a).await?, ResultCode::Offered.payload());
        let actor = admitted[1].runtime_actor.ok_or("actor")?;
        let original = runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        for _ in 0..3 {
            let mut runtime = runtime.lock().await;
            let p = runtime.read_actor_position(actor).map_err(debug)?;
            runtime
                .borrow_movement_position()
                .commit_cardinal(
                    p,
                    crate::foundation::MovementLocalPosition {
                        x: p.position().x + 1,
                        ..p.position()
                    },
                )
                .map_err(debug)?;
        }
        let walked_away = owner
            .trade_observation(admitted[0].game_session_id)
            .await
            .ok_or("walk away cancellation")?
            .1;
        assert_eq!((walked_away.phase, walked_away.reason), (4, 2));
        assert_eq!(a.trade(offer_a).await?, ResultCode::TooFar.payload());
        for _ in 0..3 {
            let mut runtime = runtime.lock().await;
            let p = runtime.read_actor_position(actor).map_err(debug)?;
            runtime
                .borrow_movement_position()
                .commit_cardinal(
                    p,
                    crate::foundation::MovementLocalPosition {
                        x: p.position().x - 1,
                        ..p.position()
                    },
                )
                .map_err(debug)?;
        }
        assert_eq!(
            runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            original
        );
        assert_eq!(a.trade(offer_a).await?, ResultCode::Offered.payload());
        // Logout's pre-fence reads can occupy the root's single holder. An unavailable
        // observation must retain the offered dialog, rather than invent a rejection.
        let before_contention = owner
            .trade_observation(admitted[0].game_session_id)
            .await
            .ok_or("before root contention")?;
        assert_eq!(before_contention.1.phase, 1);
        // Exercise the background refresh at the exact point where the fixture
        // takes a holder to qualify its unavailable-observation path.
        let checkout = DurabilityRoot::with_holder_owner(async {
            let budget = crate::gameplay_transport::AdmissionRetryBudget::for_foreground_root(
                &admitted[0].game_session_id,
                &h.root,
            )?;
            let held = tokio::time::timeout(
                std::time::Duration::from_secs(15),
                budget.retry_command_guard(async || {
                    // Try checkout under the lane, then release it before waiting
                    // for the holder. A retry must also yield its FIFO reservation
                    // while the current lane owner finishes.
                    let _lane = h
                        .root
                        .without_holder_reservation(owner.spell_lane.acquire())
                        .await
                        .map_err(|_| crate::durability::DurabilityError::InvalidStoredState)?;
                    crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())
                }),
            )
            .await
            .map_err(|_| "trade contention probe did not acquire the lane and holder")?
            .map_err(|error| format!("trade contention probe holder checkout: {error:?}"))?;
            Ok::<_, Box<dyn std::error::Error>>(held)
        });
        let (refreshed, held) = join_two(
            DurabilityRoot::with_holder_owner(owner.staff_refresh(admitted[0])),
            checkout,
        )
        .await;
        assert!(refreshed);
        let held = held?;
        let during_contention = owner
            .trade_observation(admitted[0].game_session_id)
            .await
            .ok_or("during root contention")?;
        assert_eq!(during_contention, before_contention);
        held.run(|_, _| Box::pin(async { Ok(()) })).await?;
        let logged_out = b.command(23, &[]).await?;
        assert_eq!(
            oteryn_protocol_oteryn::logout::decode_logout_result(&logged_out).map_err(debug)?,
            oteryn_protocol_oteryn::logout::LogoutResult::Accepted
        );
        // Explicit native logout cancels the partner before releasing the lease.
        loop {
            let (_, state, _) = owner
                .trade_observation(admitted[0].game_session_id)
                .await
                .ok_or("after logout")?;
            if state.phase == 4 {
                assert_eq!(state.reason, 2);
                break;
            }
            tokio::task::yield_now().await;
        }
        a.close().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    if let Some(interrupted) = interrupt_commit {
        let before = antidup::totals(&h.pool).await?;
        let exchange = join_two(serving, driving);
        if interrupted {
            antidup::interrupt(&h.pool, TRADE_WRITE_LOCK, exchange).await?;
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_player_trades")
                    .fetch_one(&h.pool)
                    .await?,
                0,
            );
        } else {
            let (_, result) =
                tokio::time::timeout(std::time::Duration::from_secs(60), exchange).await?;
            result?;
        }
        antidup::unchanged_after(&h.pool, &before, async {
            antidup::relogin_character(
                &h.pool,
                &h.root,
                admitted[0],
                *currents[0].commit().character_id().as_bytes(),
                id(110),
            )
            .await?;
            Ok(())
        })
        .await?;
        return Ok(());
    }
    let (_, result) = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        join_two(serving, driving),
    )
    .await?;
    result?;
    if check_capacity || quest_hand_in {
        return Ok(());
    }
    let markers: (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE cause='offline_settlement'), count(*) FILTER (WHERE cause='logout') FROM game_character_training_markers",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        markers,
        (2, i64::from(!inspection)),
        "default training preserves trade; only explicit logout writes its marker"
    );
    if inspection {
        return Ok(());
    }
    let request = owner
        .states
        .player_trades
        .completed_request()
        .ok_or("committed native request")?;
    let restarted = DurabilityRoot::connect_test_runtime(&h.database.url)?;
    assert!(restarted.maintain_ready_once().await?);
    let recovered = restarted
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    assert_eq!(
        restarted
            .reconcile_player_trade(&recovered, request)
            .await?,
        Ok(crate::durability::player_trade::TradeReceipt::AlreadyCommitted)
    );
    for (current, expected) in currents.iter().zip([93, 91]) {
        let character =
            crate::domain::CharacterId::from_bytes(*current.commit().character_id().as_bytes())
                .map_err(debug)?;
        let backpack = restarted
            .read_character_backpack(&recovered, character)
            .await?
            .ok_or("restart backpack")?;
        assert_eq!(backpack.entries.len(), 1);
        assert_eq!(backpack.entries[0].item.item_instance_id, id(expected));
        assert_eq!(
            backpack.entries[0].item.quantity,
            if contents { 1 } else { 3 }
        );
    }
    assert_eq!(sqlx::query_scalar::<_,i64>("SELECT count(*) FROM game_item_audit_outbox a JOIN game_player_trades t ON t.event_id=a.event_id").fetch_one(&h.pool).await?,1);
    Ok(())
}

// Exercise the real read-only owner under ordinary command reservations. The existing
// scenario above also runs the full TCP ingress, replay and durable exchange path.
async fn read_priority_case(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &[AdmittedSession],
    targets: &[EntityRef],
    case: ReadCase,
) -> TestResult {
    use crate::gameplay_transport::session_ingress::SessionCommandStream;
    for session in admitted {
        let expected = crate::gameplay_transport::character_gameplay_fence::current(
            owner,
            session.game_session_id,
            true,
        )
        .await
        .ok_or("separate canonical fence reads")?;
        let batched = owner
            .current_quest_fence_durable(session.game_session_id)
            .await?
            .ok_or("batched canonical fence")?;
        assert_eq!(
            batched, expected,
            "batch preserves every current generation and revision"
        );
        owner.trade_open(*session).await.ok_or("open trade owner")?;
    }
    let mut streams = [
        SessionCommandStream::open(Some(&owner.states.command_ingress), &admitted[0])
            .ok_or("first command stream")?,
        SessionCommandStream::open(Some(&owner.states.command_ingress), &admitted[1])
            .ok_or("second command stream")?,
    ];
    assert_eq!(
        reserved_trade_command(
            owner,
            admitted[0],
            &mut streams[0],
            1,
            Intent::Offer {
                partner: targets[1],
                item: 2
            },
            Some(id(91))
        )
        .await?,
        ResultCode::Offered,
    );
    // The destination preflight yielded to this offer. Exercise the safe-exit boundary
    // directly while the real peer's offer is open.
    assert!(matches!(
        owner.logout_session_as(admitted[1], true).await,
        Err(oteryn_protocol_oteryn::channel_switch::SwitchLock::Trade)
    ));
    assert_eq!(
        trade_command_handoff(
            h,
            owner,
            reserved_trade_command(
                owner,
                admitted[1],
                &mut streams[1],
                1,
                Intent::Offer {
                    partner: targets[0],
                    item: 2
                },
                Some(id(93)),
            )
        )
        .await?,
        ResultCode::Offered,
    );
    let (_, state, _) = owner
        .trade_observation(admitted[0].game_session_id)
        .await
        .ok_or("ready trade")?;
    assert_eq!(state.phase, 2);
    let trade_id = state.trade_id.ok_or("trade id")?;
    if matches!(case, ReadCase::StalePartnerFence) {
        let room = owner
            .rooms()
            .gate_attack_target()
            .ok_or("trade sight room")?;
        let actors = [
            admitted[0].runtime_actor.ok_or("first actor")?,
            admitted[1].runtime_actor.ok_or("partner actor")?,
        ];
        let sight = {
            let runtime = owner.runtime.lock().await;
            let objects = owner.door.lock().await;
            let from = runtime
                .read_actor_position(actors[0])
                .map_err(debug)?
                .position();
            let to = runtime
                .read_actor_position(actors[1])
                .map_err(debug)?
                .position();
            crate::durability::native_world_read::TradeSightRead::prepare(
                room, &runtime, &*objects, from, to,
            )
            .map_err(debug)?
        };
        let fences = [
            admitted[0].item_fence.ok_or("first fence")?,
            admitted[1].item_fence.ok_or("partner fence")?,
        ];
        for side in 0..2 {
            let command = CommandRef::new(
                admitted[side].game_session_id,
                CommandId::new(2).map_err(debug)?,
            );
            let result = sight
                .read(
                    owner.root,
                    owner.character,
                    owner.holder,
                    room,
                    &fences,
                    command,
                )
                .await?;
            assert_eq!(result, Some(true));
            let mut stale_fences = fences;
            stale_fences[1 - side].character_lease_generation += 1;
            let result = sight
                .read(
                    owner.root,
                    owner.character,
                    owner.holder,
                    room,
                    &stale_fences,
                    command,
                )
                .await?;
            assert_eq!(result, None);
        }
        return Ok(());
    }
    if matches!(case, ReadCase::MissingPartner) {
        owner
            .states
            .player_trades
            .remove_live_for_test(admitted[1].game_session_id)
            .ok_or("partner live state")?;
        let session = admitted[0].game_session_id;
        let (_, state, inventory_changed) = owner
            .trade_observation(session)
            .await
            .ok_or("closed trade state")?;
        assert_eq!(
            (state.phase, state.reason, inventory_changed),
            (4, 4, false)
        );
        assert!(!owner.states.player_trades.open(session));
        return Ok(());
    }
    if matches!(case, ReadCase::LookDuringMovement) {
        // A busy holder restarts the whole Look on fresh positions, so stop the
        // first attempt inside its own SQL read, after it captured the positions.
        let mut locker = h.pool.begin().await?;
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *locker)
            .await?;
        sqlx::query("LOCK TABLE game_durability_admission_account_guards IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *locker)
            .await?;
        let mut look = std::pin::pin!(reserved_trade_command(
            owner,
            admitted[0],
            &mut streams[0],
            2,
            Intent::Look {
                trade_id,
                counter_offer: true
            },
            None,
        ));
        tokio::select! {
            result = &mut look => return Err(format!("Look returned before movement: {:?}", result?).into()),
            result = wait_for_trade_sql_lock(&h.pool, pid) => result?,
        }
        {
            let mut runtime = owner
                .runtime
                .try_lock()
                .map_err(|_| "Look held the runtime")?;
            let partner = admitted[1].runtime_actor.ok_or("partner")?;
            let prior = runtime.read_actor_position(partner).map_err(debug)?;
            let at = prior.position();
            runtime
                .borrow_movement_position()
                .commit_cardinal(
                    prior,
                    crate::foundation::MovementLocalPosition { y: at.y + 1, ..at },
                )
                .map_err(debug)?;
        }
        locker.rollback().await?;
        assert_eq!(look.await?, ResultCode::Stale);
        assert!(owner.states.player_trades.open(admitted[0].game_session_id));
        return Ok(());
    }
    if matches!(case, ReadCase::AcceptDuringMovement) {
        let mut locker = h.pool.begin().await?;
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *locker)
            .await?;
        sqlx::query("LOCK TABLE game_durability_admission_account_guards IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *locker)
            .await?;
        let mut accept = std::pin::pin!(reserved_trade_command(
            owner,
            admitted[0],
            &mut streams[0],
            2,
            Intent::Accept { trade_id },
            None,
        ));
        tokio::select! {
            result = &mut accept => return Err(format!("accept ended during SQL contention: {:?}", result?).into()),
            result = wait_for_trade_sql_lock(&h.pool, pid) => result?,
        }
        {
            let mut runtime = owner
                .runtime
                .try_lock()
                .map_err(|_| "accept held the runtime during SQL")?;
            move_trade_partner_away(&mut runtime, admitted[1])?;
        }
        locker.rollback().await?;
        assert_eq!(accept.await?, ResultCode::TooFar);
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_player_trades")
                .fetch_one(&h.pool)
                .await?,
            0
        );
        return Ok(());
    }
    trade_inspection_retries_busy_spell_lane(
        owner,
        admitted[0],
        state.counter.ok_or("current counter offer")?,
    )
    .await?;
    trade_inspection_and_look_finish_in_fifo_order(
        h,
        owner,
        admitted[0],
        &mut streams[0],
        trade_id,
    )
    .await?;
    let (_, looked, _) = owner
        .trade_observation(admitted[0].game_session_id)
        .await
        .ok_or("looked trade")?;
    assert_eq!(looked.phase, 2, "a busy Look must keep the READY dialog");
    assert!(!looked.look.is_empty());
    assert_eq!(
        reserved_trade_command(
            owner,
            admitted[0],
            &mut streams[0],
            3,
            Intent::Accept { trade_id },
            None
        )
        .await?,
        ResultCode::Accepted,
    );
    if matches!(case, ReadCase::RecoverAfterMovement) {
        let mut locker = h.pool.begin().await?;
        let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *locker)
            .await?;
        sqlx::query("LOCK TABLE game_player_trades IN SHARE MODE")
            .execute(&mut *locker)
            .await?;
        {
            let mut accept = std::pin::pin!(reserved_trade_command(
                owner,
                admitted[1],
                &mut streams[1],
                2,
                Intent::Accept { trade_id },
                None,
            ));
            tokio::select! {
                result = &mut accept => return Err(format!("accept ended before its exchange was interrupted: {:?}", result?).into()),
                result = wait_for_trade_sql_lock(&h.pool, pid) => result?,
            }
            // This lock blocks the INSERT, after both accepts have frozen the request.
            // Dropping the in-flight command here rolls back its writer.
        }
        {
            let mut runtime = owner
                .runtime
                .try_lock()
                .map_err(|_| "exchange held the runtime during SQL")?;
            move_trade_partner_away(&mut runtime, admitted[1])?;
        }
        locker.rollback().await?;
        // A cancelled writer returns its PostgreSQL connection asynchronously.
        // Start recovery when the holder is idle to exercise the absent-receipt path.
        tokio::time::timeout(std::time::Duration::from_secs(4), async {
            h.root.await_ready().await
        })
        .await??;
        let _permit = owner.spell_lane_permit().await?;
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_player_trades")
                .fetch_one(&h.pool)
                .await?,
            1,
            "a frozen exchange must settle even after the participants move"
        );
        return Ok(());
    }
    assert_eq!(
        trade_command_handoff(
            h,
            owner,
            reserved_trade_command(
                owner,
                admitted[1],
                &mut streams[1],
                2,
                Intent::Accept { trade_id },
                None,
            )
        )
        .await?,
        ResultCode::Completed,
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_player_trades")
            .fetch_one(&h.pool)
            .await?,
        1,
        "one atomic exchange"
    );
    Ok(())
}

async fn wait_for_trade_sql_lock(pool: &sqlx::PgPool, pid: i32) -> TestResult {
    tokio::time::timeout(std::time::Duration::from_secs(4), async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT FROM pg_stat_activity WHERE $1 = ANY(pg_blocking_pids(pid)))",
            )
            .bind(pid)
            .fetch_one(pool)
            .await?;
            if waiting {
                return Ok::<_, sqlx::Error>(());
            }
        }
    })
    .await??;
    Ok(())
}

fn move_trade_partner_away(runtime: &mut ChannelRuntimeV1, partner: AdmittedSession) -> TestResult {
    let actor = partner.runtime_actor.ok_or("partner actor")?;
    for _ in 0..3 {
        let prior = runtime.read_actor_position(actor).map_err(debug)?;
        runtime
            .borrow_movement_position()
            .commit_cardinal(
                prior,
                crate::foundation::MovementLocalPosition {
                    x: prior.position().x + 1,
                    ..prior.position()
                },
            )
            .map_err(debug)?;
    }
    Ok(())
}

async fn reserved_trade_command(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    stream: &mut crate::gameplay_transport::session_ingress::SessionCommandStream,
    id: u64,
    intent: Intent,
    item: Option<[u8; 16]>,
) -> TestResult<ResultCode> {
    use crate::gameplay_transport::{item_view::ItemKey, session_ingress::CommandAction};
    assert!(matches!(
        stream.begin(id, 1, id - 1, false),
        Ok(CommandAction::Execute)
    ));
    let result = owner
        .trade_command(admitted, id, intent, item.map(ItemKey::Instance))
        .await
        .ok_or("trade command ended without a result")?;
    let frame = oteryn_protocol_oteryn::encode_command_result(
        1,
        id,
        id,
        CommandStatus::Accepted,
        &result.payload(),
    )
    .map_err(debug)?;
    stream
        .terminalize_with(id, &frame, || {
            owner.player_trade_terminalized(admitted.game_session_id, id);
        })
        .ok_or("terminalize trade command")?;
    Ok(result)
}

async fn trade_inspection_retries_busy_spell_lane(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    counter: wire::Offer,
) -> TestResult {
    use crate::gameplay_transport::HOLDER_TICKET_REGISTERED;
    use oteryn_protocol_oteryn::inspection::Request;
    use std::sync::Arc;
    use tokio::sync::Notify;

    let lane = owner.spell_lane.try_acquire().ok_or("hold spell lane")?;
    let registered = Arc::new(Notify::new());
    let inspection = DurabilityRoot::with_holder_owner(HOLDER_TICKET_REGISTERED.scope(
        Arc::clone(&registered),
        owner.inspection_command(
            admitted,
            2,
            Request::Trade {
                counter: true,
                index: 0,
            },
            None,
        ),
    ));
    let mut inspection = std::pin::pin!(inspection);
    tokio::select! {
        () = registered.notified() => {},
        reply = &mut inspection => {
            return Err(format!("trade inspection returned before entering the holder FIFO: {reply:?}").into());
        }
    }
    drop(lane);
    let reply = inspection.await;
    assert_eq!(reply.status, 1);
    assert_eq!(reply.items.len(), 1);
    assert_eq!(reply.items[0].definition_ref, counter.definition);
    assert_eq!(reply.items[0].count, counter.count);
    Ok(())
}

async fn trade_inspection_and_look_finish_in_fifo_order(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    stream: &mut crate::gameplay_transport::session_ingress::SessionCommandStream,
    trade_id: [u8; 16],
) -> TestResult {
    use crate::gameplay_transport::{HOLDER_TICKET_REGISTERED, inspection::TRADE_BEFORE_METADATA};
    use oteryn_protocol_oteryn::inspection::Request;
    use std::sync::Arc;
    use tokio::sync::Notify;

    let held =
        crate::gameplay_transport::fixture_checkout(h.root.checkout_background_semantic_pass())?;
    let registered = Arc::new(Notify::new());
    let barrier = Arc::new((Notify::new(), Notify::new()));
    let inspection = DurabilityRoot::with_holder_owner(HOLDER_TICKET_REGISTERED.scope(
        Arc::clone(&registered),
        TRADE_BEFORE_METADATA.scope(
            Arc::clone(&barrier),
            owner.inspection_command(
                admitted,
                2,
                Request::Trade {
                    counter: true,
                    index: 0,
                },
                None,
            ),
        ),
    ));
    let mut inspection = std::pin::pin!(inspection);
    tokio::select! {
        () = registered.notified() => {},
        reply = &mut inspection => panic!("inspection returned before the holder: {reply:?}"),
    }
    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    tokio::select! {
        () = barrier.0.notified() => {},
        reply = &mut inspection => panic!("inspection returned before metadata: {reply:?}"),
    }
    assert!(
        matches!(
            crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass()),
            Err(crate::durability::DurabilityError::RootNotReady)
        ),
        "the first successful trade read must keep the ticket through metadata"
    );
    let look_registered = Arc::new(Notify::new());
    let look = DurabilityRoot::with_holder_owner(HOLDER_TICKET_REGISTERED.scope(
        Arc::clone(&look_registered),
        reserved_trade_command(
            owner,
            admitted,
            stream,
            2,
            Intent::Look {
                trade_id,
                counter_offer: true,
            },
            None,
        ),
    ));
    let mut look = std::pin::pin!(look);
    tokio::time::timeout(crate::gameplay_transport::COMMAND_HOLDER_WINDOW, async {
        tokio::select! {
            () = look_registered.notified() => {},
            result = &mut look => panic!("Look returned before its inspection predecessor: {result:?}"),
        }
    })
    .await?;
    assert!(
        owner.runtime.try_lock().is_ok() && owner.spell_lane.try_observe_read_fence().is_some(),
        "Look must release both owners while waiting for the inspection ticket"
    );
    barrier.1.notify_one();
    let (reply, result) =
        tokio::time::timeout(crate::gameplay_transport::COMMAND_HOLDER_WINDOW, async {
            tokio::join!(inspection, look)
        })
        .await?;
    assert_eq!(result?, ResultCode::Offered);
    assert_eq!(reply.status, 1);
    assert_eq!(reply.items[0].count, 3);
    Ok(())
}

async fn trade_command_handoff(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    command: impl std::future::Future<Output = TestResult<ResultCode>>,
) -> TestResult<ResultCode> {
    use std::{future::Future, task::Poll};
    let root = &h.root;
    let held =
        crate::gameplay_transport::fixture_checkout(root.checkout_background_semantic_pass())
            .map_err(debug)?;
    let command = DurabilityRoot::with_holder_owner(command);
    let mut command = std::pin::pin!(command);
    let first = std::future::poll_fn(|cx| Poll::Ready(command.as_mut().poll(cx))).await;
    assert!(
        first.is_pending(),
        "a busy trade read must await the holder"
    );
    assert!(
        owner.runtime.try_lock().is_ok() && owner.spell_lane.try_observe_read_fence().is_some(),
        "a trade command waiting behind an inspection must release runtime and lane"
    );
    held.run(|_, _| Box::pin(async { Ok(()) })).await?;
    // The waiting command has not been repolled since the holder returned.
    for _ in 0..16 {
        assert!(matches!(
            crate::gameplay_transport::fixture_checkout(root.checkout_background_semantic_pass()),
            Err(crate::durability::DurabilityError::RootNotReady)
        ));
    }
    crate::durability::DurabilityRoot::with_background_holder(async {
        // Tick consumers use the ordinary journal/Character checkout, including
        // spawned root work, rather than the explicit monster background API.
        let _observation = root.foreground_demand()?;
        let background = root.clone();
        root.spawn_task(async move {
            assert!(matches!(
                crate::gameplay_transport::fixture_checkout(background.checkout_semantic_pass()),
                Err(crate::durability::DurabilityError::RootNotReady)
            ));
            Ok::<(), crate::durability::DurabilityError>(())
        })
        .await
        .map_err(debug)??;
        Ok::<(), Box<dyn std::error::Error>>(())
    })
    .await?;
    let result = command.await?;
    crate::gameplay_transport::fixture_checkout(root.checkout_background_semantic_pass())?
        .run(|_, _| Box::pin(async { Ok(()) }))
        .await?;
    Ok(result)
}

struct Peer {
    writer: std::sync::Arc<Mutex<tokio::io::WriteHalf<tokio::io::DuplexStream>>>,
    frames: tokio::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>,
    reader: tokio::task::JoinHandle<()>,
    next: u64,
    last_inventory: Option<item_view::CharacterInventory>,
    last_trade: Option<Vec<u8>>,
    trade_revision: u64,
    details: bool,
    sequence: u64,
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl Peer {
    async fn open(stream: tokio::io::DuplexStream) -> TestResult<Self> {
        let (mut read, write) = tokio::io::split(stream);
        let writer = std::sync::Arc::new(Mutex::new(write));
        let ack_writer = std::sync::Arc::clone(&writer);
        let (tx, frames) = tokio::sync::mpsc::channel(256);
        // Real peers keep answering liveness even while the other player is deciding.
        let reader = tokio::spawn(async move {
            loop {
                let frame = read_frame(&mut read).await;
                if let Ok(bytes) = &frame
                    && let Ok(envelope) = decode_wire_envelope(bytes)
                    && envelope.message_type() == MessageType::LivenessProbe
                {
                    let ack = oteryn_protocol_oteryn::decode_liveness_probe(envelope.payload())
                        .and_then(|probe| oteryn_protocol_oteryn::encode_liveness_ack(1, probe, 0));
                    let Ok(ack) = ack else {
                        break;
                    };
                    if write_frame(&mut *ack_writer.lock().await, &ack)
                        .await
                        .is_err()
                    {
                        break;
                    }
                    continue;
                }
                let failed = frame.is_err();
                if tx.send(frame).await.is_err() || failed {
                    break;
                }
            }
        });
        let mut peer = Self {
            writer,
            frames,
            reader,
            next: 1,
            last_inventory: None,
            last_trade: None,
            trade_revision: 1,
            details: false,
            sequence: 0,
        };
        loop {
            let frame = peer.read().await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        Ok(peer)
    }
    async fn read(&mut self) -> TestResult<Vec<u8>> {
        let frame = self.frames.recv().await.ok_or("peer reader ended")??;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.server_sequence() != 0 {
            self.sequence += 1;
            assert_eq!(envelope.server_sequence(), self.sequence);
        }
        Ok(frame)
    }
    async fn capacity(
        &mut self,
    ) -> TestResult<oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity> {
        loop {
            let frame = self.read().await?;
            if let Some(value) = capacity_frame(&frame, &[4, 6, 21, 60, 508])? {
                return Ok(value);
            }
            self.capture(&frame)?;
        }
    }
    async fn close(&mut self) -> TestResult {
        self.writer.lock().await.shutdown().await?;
        Ok(())
    }
    async fn send(
        &mut self,
        id: u64,
        kind: u32,
        payload: &[u8],
    ) -> TestResult<(CommandStatus, Vec<u8>)> {
        let frame = encode_client_command(
            1,
            &ClientCommandValue {
                command_id: id,
                command_type: kind,
                payload,
            },
        )
        .map_err(debug)?;
        write_frame(&mut *self.writer.lock().await, &frame).await?;
        loop {
            let frame = self.read().await?;
            let e = decode_wire_envelope(&frame).map_err(debug)?;
            if e.message_type() == MessageType::CommandResult {
                let r = decode_command_result(e.payload()).map_err(debug)?;
                assert_eq!(r.command_id, id);
                return Ok((r.status, r.payload.to_vec()));
            }
            self.capture(&frame)?;
        }
    }
    fn capture(&mut self, frame: &[u8]) -> TestResult {
        let e = decode_wire_envelope(frame).map_err(debug)?;
        if e.message_type() == MessageType::StateDelta {
            let d = decode_state_delta(e.payload()).map_err(debug)?;
            if d.domain_id == wire::STATE_DOMAIN_PLAYER_TRADE {
                assert_eq!(d.base_revision, self.trade_revision);
                assert!(d.new_revision > self.trade_revision);
                self.trade_revision = d.new_revision;
                self.last_trade = Some(d.payload.to_vec());
            }
            if d.domain_id == 9 {
                self.last_inventory = Some(
                    item_view::decode_character_inventory_with_equip_drop(d.payload, self.details)
                        .map_err(debug)?,
                );
            }
        }
        Ok(())
    }
    async fn command(&mut self, kind: u32, payload: &[u8]) -> TestResult<Vec<u8>> {
        let r = self.send(self.next, kind, payload).await?;
        self.next += 1;
        assert_eq!(
            r.0,
            CommandStatus::Accepted,
            "command {kind}, id {}, intent {:?}, result {:?}",
            self.next - 1,
            wire::decode_intent(payload),
            r.1
        );
        Ok(r.1)
    }

    async fn inspect(
        &mut self,
        request: oteryn_protocol_oteryn::inspection::Request,
        retry_unavailable: bool,
    ) -> TestResult<oteryn_protocol_oteryn::inspection::Reply> {
        use oteryn_protocol_oteryn::inspection as wire;
        use std::time::Duration;

        let payload = wire::encode_request(request).map_err(debug)?;
        tokio::time::timeout(Duration::from_secs(12), async {
            // Pace retries against the server's sliding one-second LOOK limit.
            let mut attempts = tokio::time::interval(Duration::from_secs(1));
            attempts.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                attempts.tick().await;
                let reply = self
                    .command(wire::COMMAND_TYPE_INSPECTION, &payload)
                    .await?;
                let reply = wire::decode_reply(&reply).map_err(debug)?;
                if !retry_unavailable || reply.status != 2 {
                    return Ok(reply);
                }
                assert!(reply.items.is_empty());
            }
        })
        .await
        .map_err(|_| format!("inspection {request:?} did not become available"))?
    }

    async fn open_container(
        &mut self,
        handle: item_view::ItemHandle,
    ) -> TestResult<item_view::ItemHandle> {
        use oteryn_protocol_oteryn::container_tree as tree;
        let payload = tree::encode_container_view_intent(&tree::ContainerViewIntent::Open {
            handle,
            replace_view: None,
        })
        .map_err(debug)?;
        let reply = self
            .command(tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT, &payload)
            .await?;
        assert_eq!(
            tree::decode_container_view_result(&reply).map_err(debug)?,
            tree::ContainerViewOutcome::Opened
        );
        loop {
            let frame = self.read().await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::StateDelta {
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if delta.domain_id == tree::STATE_DOMAIN_CONTAINER_VIEWS {
                    let views = tree::decode_container_views(delta.payload).map_err(debug)?;
                    if let Some(view) = views
                        .views
                        .iter()
                        .find(|view| view.container_handle == handle)
                    {
                        return Ok(view.entries.first().ok_or("container child")?.handle);
                    }
                }
            }
            self.capture(&frame)?;
        }
    }
    async fn trade(&mut self, intent: Intent) -> TestResult<Vec<u8>> {
        let r = self
            .command(78, &wire::encode_intent(intent).map_err(debug)?)
            .await?;
        Ok(r)
    }
    async fn trade_state(&mut self, state: &wire::State) -> TestResult {
        let expected =
            wire::encode_state_negotiated(state, self.details, self.details).map_err(debug)?;
        while self.last_trade.as_ref() != Some(&expected) {
            let frame = self.read().await?;
            self.capture(&frame)?;
        }
        if self.details {
            let decoded = wire::decode_state_negotiated(
                self.last_trade.as_deref().ok_or("trade bytes")?,
                true,
                true,
            )
            .map_err(debug)?;
            let panel = oteryn_dev_client::client_ui::player_trade::PlayerTradePanel {
                selected: true,
                state: Some(decoded),
                ..Default::default()
            };
            assert_eq!(
                panel.state.as_ref().ok_or("retained trade UI")?.contents,
                state.contents
            );
        }
        Ok(())
    }
    async fn inventory(&mut self, definition: std::num::NonZeroU32) -> TestResult {
        while self.last_inventory.as_ref().is_none_or(|i| {
            i.entries
                .first()
                .is_none_or(|e| e.item_definition_ref != definition)
        }) {
            let frame = self.read().await?;
            self.capture(&frame)?;
        }
        Ok(())
    }
}

pub(super) fn capacity_frame(
    frame: &[u8],
    selected: &[u32],
) -> TestResult<Option<oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity>> {
    use oteryn_protocol_oteryn::world_spatial_entities::{
        DeltaSidecar, EntityFields, decode_world_spatial_entities_delta_with_sidecar,
    };
    let envelope = decode_wire_envelope(frame).map_err(debug)?;
    if envelope.message_type() != MessageType::StateDelta {
        return Ok(None);
    }
    let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
    if delta.domain_id != 1 || delta.delta_type != 2 {
        return Ok(None);
    }
    let (_, _, sidecar) = decode_world_spatial_entities_delta_with_sidecar(
        delta.payload,
        EntityFields::selected(selected),
    )
    .map_err(debug)?;
    Ok(match sidecar {
        Some(DeltaSidecar::InventoryCapacity(value)) => Some(value),
        _ => None,
    })
}
