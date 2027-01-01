//! QUICKLOOT: production router, item owner, replay and real PostgreSQL custody.
use super::fixture::{Harness, debug, id, run};
use super::placed_corpse_fixtures::fixture_corpse;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::item_mint::*;
use crate::durability::item_transfer::ItemWeightLookup;
use crate::foundation::{CommandStatus, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_protocol_oteryn::quick_loot::*;

#[path = "quick_loot/from_memory.rs"]
mod from_memory;
#[path = "quick_loot/session_fence.rs"]
mod session_fence;

const PLATINUM_COIN: &str = "oteryn:item.tibia.i3035";

#[test]
fn quick_loot_postgres_dispatch_assignment_transfer_replay_and_fences() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-loot", scenario)
}

fn request(action: QuickLootAction) -> QuickLootRequest {
    QuickLootRequest {
        action,
        corpse: None,
        category: None,
        recipient: None,
        recipient_id: None,
        fallback_to_main: false,
        filter_mode: None,
        filter_definition_ref: None,
    }
}

#[test]
fn quick_loot_pouch_postgres_dispatch_unlimited_slots_coin_only_and_weight() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-pouch", || {
        scenario_with_loot(LootScenario::Pouch)
    })
}

#[test]
fn gold_pouch_first_assignment_from_fulfilment_id_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-pouch-fulfilment", || {
        scenario_with_loot(LootScenario::PouchFulfilment)
    })
}

#[test]
fn nearby_quick_loot_skips_player_bodies_but_explicit_click_loots() -> TestResult {
    let Ok(_) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-player-corpse", || {
        scenario_with_loot(LootScenario::PlayerCorpse)
    })
}

fn scenario() -> TestResult {
    scenario_with_loot(LootScenario::Ordinary)
}

pub(super) fn lost_ack_scenario() -> TestResult {
    scenario_with_loot(LootScenario::LostAck(None))
}

#[test]
fn quick_loot_postgres_click_transfers_only_the_selected_stack() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-loot-single", || {
        scenario_with_loot(LootScenario::Single)
    })
}

#[test]
fn quick_loot_postgres_handle_click_moves_only_the_selected_stack_and_refuses_unknown() -> TestResult
{
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-loot-handle", || {
        scenario_with_loot(LootScenario::Handle)
    })
}

#[test]
fn quick_loot_postgres_dispatch_nested_corpse_items_keep_rights_order_and_custody() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-loot-nested", || {
        scenario_with_loot(LootScenario::Nested)
    })
}

#[test]
fn quick_loot_postgres_clock_retires_skipped_nested_corpse_contents() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-loot-nested-decay", || {
        scenario_with_loot(LootScenario::NestedDecay)
    })
}

#[test]
fn quick_loot_postgres_excludes_suspended_featherweight() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-loot-featherweight", || {
        scenario_with_loot(LootScenario::Featherweight)
    })
}

#[test]
fn quick_loot_postgres_excludes_featherweight_after_waiting_for_capacity() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-loot-featherweight-cutoff", || {
        scenario_with_loot(LootScenario::FeatherweightCutoff)
    })
}

#[test]
fn quick_loot_postgres_successor_refuses_legacy_receipt_through_serve() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-loot-legacy", || {
        scenario_with_loot(LootScenario::LegacyReceipt)
    })
}

#[test]
fn quick_loot_postgres_wire_command_type_alias_refused_through_serve() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-loot-type-alias", || {
        scenario_with_loot(LootScenario::TypeAlias)
    })
}

#[test]
fn bakragore_uncredited_child_with_witness_transfers_to_inventory() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("bakragore-inventory", || {
        scenario_with_loot(LootScenario::Bakragore { nested: false })
    })
}

#[test]
fn bakragore_uncredited_child_with_witness_quick_loots_to_container() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("bakragore-container", || {
        scenario_with_loot(LootScenario::Bakragore { nested: true })
    })
}

#[test]
fn quick_loot_accepts_bundle_corpse_under_entry_activation_frame() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-loot-bundle-frame", || {
        scenario_with_loot(LootScenario::BundleFrame)
    })
}

#[test]
fn corpse_use_recovers_initial_durable_read_failure_postgres() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("corpse-first-open", || {
        scenario_with_loot(LootScenario::CorpseReadFailure)
    })
}

#[test]
fn quick_loot_postgres_loot_all_from_memory_is_saved_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("quick-loot-memory", || {
        scenario_with_loot(LootScenario::FromMemory)
    })
}

#[derive(Clone, Copy)]
enum LootScenario {
    FromMemory,
    Ordinary,
    BundleFrame,
    Pouch,
    PouchFulfilment,
    Single,
    Handle,
    Nested,
    NestedDecay,
    CorpseReadFailure,
    Featherweight,
    FeatherweightCutoff,
    LegacyReceipt,
    TypeAlias,
    LostAck(Option<QuickLootTargetVersion>),
    TargetFence,
    Bakragore { nested: bool },
    PlayerCorpse,
}

fn scenario_with_loot(scenario: LootScenario) -> TestResult {
    let pouch = matches!(
        scenario,
        LootScenario::Pouch | LootScenario::PouchFulfilment
    );
    let nested = matches!(scenario, LootScenario::Nested | LootScenario::NestedDecay);
    let decay = matches!(scenario, LootScenario::NestedDecay);
    let cutoff = matches!(scenario, LootScenario::FeatherweightCutoff);
    let featherweight = cutoff || matches!(scenario, LootScenario::Featherweight);
    let player_corpse = matches!(scenario, LootScenario::PlayerCorpse);
    run(async |admin| {
        let harness = Harness::create_with_admission_seed(admin, "quick_loot", true, false).await?;
        let recovery = if matches!(scenario, LootScenario::LostAck(_)) {
            Some(super::house_transfer_fixtures::RecoverySource::start(&harness).await?)
        } else {
            None
        };
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active")?;
        let room = pin.qualified_room().clone();
        let frame_digest = pin.frame_binding().digest();
        let deps = Dependencies::with_content(
            pin.into_channel_pin(),
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        deps.runtime
            .lock()
            .await
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 7,
                    y: 0,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        let (consumer, clock, activation, _) =
            crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
        harness
            .root
            .latch_premium_activation(
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await
            .map_err(debug)?;
        let premium =
            crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation),
                Some(harness.root.clone()),
            );
        let mut owner = deps.owner(&harness, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(generation);
        deps.initialize(&owner).await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                current.current_game_session_id(),
                current.current_character_lease(),
            )
            .map_err(debug)?;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&harness.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)").bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice()).bind(generation.identity().client_artifact_digest().as_slice()).bind(frame_digest.as_slice()).execute(&harness.pool).await?;
        // Fixture provisioning only. All actions below travel through production owners.
        {
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            for seed in [70, 71] {
                sqlx::raw_sql(sqlx::AssertSqlSafe(
                    crate::durability::item_fee_burn::test_support::item(
                        seed,
                        if pouch && seed == 71 {
                            "oteryn:item.tibia.i23721"
                        } else if featherweight && seed == 71 {
                            PLATINUM_COIN
                        } else {
                            "oteryn:item.tibia.i2854"
                        },
                        "definition-r1",
                        1,
                    ),
                ))
                .execute(&mut *tx)
                .await?;
            }
            sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($2,'hex')::uuid)").bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
            if pouch {
                sqlx::query("INSERT INTO game_item_character_inbox_locations(character_id,item_instance_id,world_id,ordinal) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1)").bind(id(41).as_slice()).bind(id(71).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
                for seed in 100..121 {
                    sqlx::raw_sql(sqlx::AssertSqlSafe(
                        crate::durability::item_fee_burn::test_support::item(
                            seed,
                            "oteryn:item.tibia.i3031",
                            "definition-r1",
                            100,
                        ),
                    ))
                    .execute(&mut *tx)
                    .await?;
                    sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,encode($1,'hex')::uuid)").bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(id(71).as_slice()).bind(i64::from(seed-99)).execute(&mut *tx).await?;
                }
            } else {
                sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,1,encode($3,'hex')::uuid)").bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(71).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
            }
            tx.commit().await?;
        }
        let typed = |key: &str| TypedDefinitionRef {
            family: "Item".into(),
            production_key: key.into(),
            revision_ref: "definition-r1".into(),
        };
        let bakragore = matches!(scenario, LootScenario::Bakragore { .. });
        let corpse_key = if bakragore {
            "oteryn:item.tibia.i44012"
        } else {
            "oteryn:item.tibia.i5973"
        };
        const CHILD: &str = "oteryn:item.tibia.i43895";
        let cause = |purpose: &str, ordinal: u32| {
            let source = if (decay || bakragore) && purpose == CORPSE_MATERIALIZATION_PURPOSE_KEY {
                typed(corpse_key)
            } else if bakragore {
                TypedDefinitionRef {
                    family: "Loot".into(),
                    production_key: "oteryn:loot.creature.bakragore".into(),
                    revision_ref: "definition-r1".into(),
                }
            } else {
                TypedDefinitionRef {
                    family: "LootTable".into(),
                    production_key: "fixture:loot.quick".into(),
                    revision_ref: "definition-r1".into(),
                }
            };
            ItemMintCause::for_test(
                world,
                deps.admitted.channel_id,
                fence.scope_ownership_generation,
                99,
                1,
                source,
                purpose.into(),
                ordinal,
            )
        };
        let mut corpse = harness
            .root
            .freeze_item_mint(
                &authority,
                &harness.node,
                ItemMintRequest {
                    cause: cause(CORPSE_MATERIALIZATION_PURPOSE_KEY, 0),
                    item: typed(corpse_key),
                    quantity: 1,
                    ground: GroundPlacement {
                        spatial_position:
                            crate::durability::map_item_mint_audit::map_item_spatial_position(
                                7, 0, 7,
                            ),
                        corpse_ref: id(99).to_vec(),
                        map_revision: "map-1".into(),
                        content_revision: "content-1".into(),
                        native_room_placement_context: id(6).to_vec(),
                    },
                    content_revision: "content-1".into(),
                    ruleset_revision: "ruleset-1".into(),
                    sim_revision: "sim-1".into(),
                },
            )
            .await
            .map_err(debug)?;
        let permit = owner.optional_spell_lane_permit().await.ok_or("permit")?;
        let corpse_id = *corpse.item_instance_id();
        let items: Vec<[u8; 16]> = if bakragore {
            let child = harness
                .root
                .freeze_kill_loot_entry(
                    &authority,
                    &harness.node,
                    CorpseLootMintRequest {
                        cause: cause(CHILD, 0),
                        item: typed(CHILD),
                        quantity: 1,
                        placement: CorpseContainerPlacement {
                            corpse_item_instance_id: corpse_id,
                            placement_ordinal: 1,
                            fluid_subtype: None,
                        },
                        content_revision: "content-1".into(),
                        ruleset_revision: "ruleset-1".into(),
                        sim_revision: "sim-1".into(),
                    },
                )
                .await
                .map_err(debug)?;
            let child_id = *child.item_instance_id();
            let outcomes = harness
                .root
                .commit_kill_loot_mints(
                    &permit,
                    &authority,
                    &harness.node,
                    &mut corpse,
                    &mut [child],
                    id(41),
                    None,
                    None,
                    None,
                    None,
                )
                .await
                .map_err(debug)?;
            assert_eq!(outcomes.len(), 2);
            assert!(
                outcomes
                    .iter()
                    .all(|outcome| matches!(outcome, ItemMintOutcome::Committed(_)))
            );
            vec![child_id]
        } else if nested {
            let specs = [
                (None, 1, "oteryn:item.tibia.i3031", 60),
                (None, 2, "oteryn:item.tibia.i2854", 1),
                (Some(1), 1, "oteryn:item.tibia.i2854", 1),
                (Some(2), 1, "oteryn:item.tibia.i3031", 60),
            ];
            let mut children: Vec<ItemMintCandidate> = Vec::with_capacity(specs.len());
            for (index, (parent, ordinal, key, quantity)) in specs.into_iter().enumerate() {
                let parent = parent.map_or(corpse_id, |index: usize| {
                    *children[index].item_instance_id()
                });
                let entry = harness
                    .root
                    .freeze_kill_loot_entry(
                        &authority,
                        &harness.node,
                        CorpseLootMintRequest {
                            cause: cause("fixture:purpose.quick", u32::try_from(index + 1)?),
                            item: typed(key),
                            quantity,
                            placement: CorpseContainerPlacement {
                                corpse_item_instance_id: parent,
                                placement_ordinal: ordinal,
                                fluid_subtype: None,
                            },
                            content_revision: "content-1".into(),
                            ruleset_revision: "ruleset-1".into(),
                            sim_revision: "sim-1".into(),
                        },
                    )
                    .await
                    .map_err(debug)?;
                children.push(entry);
            }
            let outcomes = harness
                .root
                .commit_kill_loot_mints(
                    &permit,
                    &authority,
                    &harness.node,
                    &mut corpse,
                    &mut children,
                    id(41),
                    None,
                    None,
                    None,
                    None,
                )
                .await
                .map_err(debug)?;
            assert_eq!(outcomes.len(), children.len() + 1);
            assert!(
                outcomes
                    .iter()
                    .all(|outcome| matches!(outcome, ItemMintOutcome::Committed(_)))
            );
            children
                .iter()
                .map(|entry| *entry.item_instance_id())
                .collect()
        } else {
            let corpse_id = match harness
                .root
                .commit_corpse_mint(&permit, &authority, &harness.node, &mut corpse, id(41))
                .await
                .map_err(debug)?
            {
                ItemMintOutcome::Committed(value) => value.item_instance_id,
                other => return Err(debug(other)),
            };
            let mut items = Vec::new();
            for ordinal in 1..=if pouch { 3 } else { 2 } {
                let mut entry = harness
                    .root
                    .freeze_corpse_loot_mint(
                        &authority,
                        &harness.node,
                        CorpseLootMintRequest {
                            cause: cause("fixture:purpose.quick", ordinal),
                            item: typed(if ordinal == 3 {
                                "oteryn:item.tibia.i3577"
                            } else {
                                "oteryn:item.tibia.i3031"
                            }),
                            quantity: if ordinal == 3 { 1 } else { 60 },
                            placement: CorpseContainerPlacement {
                                corpse_item_instance_id: corpse_id,
                                placement_ordinal: ordinal,
                                fluid_subtype: None,
                            },
                            content_revision: "content-1".into(),
                            ruleset_revision: "ruleset-1".into(),
                            sim_revision: "sim-1".into(),
                        },
                    )
                    .await
                    .map_err(debug)?;
                match harness
                    .root
                    .commit_corpse_loot_mint(&permit, &authority, &harness.node, &mut entry)
                    .await
                    .map_err(debug)?
                {
                    ItemMintOutcome::Committed(value) => items.push(value.item_instance_id),
                    other => return Err(debug(other)),
                }
            }
            items
        };
        drop(permit);
        let assign = QuickLootRequest {
            recipient: Some(if pouch {
                QuickLootRecipient::GoldPouch
            } else {
                QuickLootRecipient::Container
            }),
            recipient_id: Some(id(71)),
            ..request(QuickLootAction::Assign)
        };
        let all = request(QuickLootAction::LootAll);
        let mut admitted = deps.admitted;
        admitted.item_fence = Some(fence);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        // The pouch run also proves the capability-757 corpse count; the other run keeps legacy bytes.
        let supported: &[u32] = if pouch {
            &[4, 6, 98, CAPABILITY_QUICK_LOOT_CORPSE_COUNT_V1]
        } else if matches!(
            scenario,
            LootScenario::TargetFence | LootScenario::LostAck(Some(_))
        ) {
            &[
                4,
                6,
                98,
                CAPABILITY_QUICK_LOOT_TARGET_HANDLES,
                CAPABILITY_QUICK_LOOT_V2,
            ]
        } else {
            &[4, 6, 98]
        };
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), supported)
                .ok_or("capabilities")?;
        assert!(admitted.continuity.selected_capabilities.contains(98));
        if matches!(
            scenario,
            LootScenario::TargetFence | LootScenario::LostAck(Some(_))
        ) {
            assert!(
                admitted
                    .continuity
                    .selected_capabilities
                    .command_selected(COMMAND_TYPE_QUICK_LOOT_V2)
            );
            assert!(
                admitted
                    .continuity
                    .selected_capabilities
                    .contains(CAPABILITY_QUICK_LOOT_V2)
            );
        }
        if matches!(scenario, LootScenario::CorpseReadFailure) {
            let result = async {
                let at = crate::durability::map_item_mint_audit::map_item_spatial_position(7, 0, 7)
                    .try_into().map_err(|_| "near corpse cell")?;
                fixture_corpse(&harness.pool, corpse_id, at, id(41), 0).await?;
                let identity = {
                    let mut runtime = owner.runtime.lock().await;
                    let creature = runtime
                        .admit_pinned_test_creature(MovementLocalPosition {
                            x: 7,
                            y: 0,
                            floor: 7,
                        })
                        .map_err(debug)?;
                    runtime
                        .commit_monster_lab_damage(creature, b"corpse-first-open", 20)
                        .map_err(debug)?;
                    let mut death = runtime.borrow_combat_death();
                    let receipt = death.committed_lethal_receipt(creature).map_err(debug)?;
                    death.project_committed_lethal(receipt).map_err(debug)?;
                    runtime
                        .bind_corpse_item(creature, corpse_id, "Item", corpse_key, "definition-r1")
                        .map_err(debug)?;
                    creature.corpse_identity()
                };
                super::corpse_decay_fixtures::assert_first_corpse_open(
                    &owner, admitted, identity, items.len(),
                ).await?;
                let custody: Vec<Vec<u8>> = sqlx::query_scalar(
                    "SELECT uuid_send(item_instance_id) FROM game_item_corpse_container_entries
                     WHERE parent_item_instance_id=encode($1,'hex')::uuid ORDER BY placement_ordinal",
                )
                .bind(corpse_id.as_slice())
                .fetch_all(&harness.pool)
                .await?;
                assert_eq!(
                    custody,
                    items.iter().map(|item| item.to_vec()).collect::<Vec<_>>()
                );
                Ok(())
            }
            .await;
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            return result;
        }
        assert!(
            crate::gameplay_transport::equipment_move::native_for_move(
                &*deps.runtime.lock().await,
                Some(generation),
                false,
                false
            )
            .is_some(),
            "pinned move content"
        );
        if let LootScenario::Bakragore { nested } = scenario {
            bakragore_child(
                &harness,
                &owner,
                &mut admitted,
                corpse_id,
                items[0],
                typed(CHILD),
                nested,
                assign,
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if matches!(
            scenario,
            LootScenario::LegacyReceipt | LootScenario::TypeAlias
        ) {
            quick_loot_receipt_guard(
                &owner,
                &mut admitted,
                &harness.pool,
                assign,
                matches!(scenario, LootScenario::LegacyReceipt),
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if featherweight {
            quick_loot_suspended_featherweight(
                &mut owner,
                admitted,
                &harness.pool,
                corpse_id,
                &items,
                cutoff,
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if matches!(scenario, LootScenario::FromMemory) {
            from_memory::loot_all(
                &owner,
                admitted,
                &harness,
                (corpse_id, corpse_key),
                &items,
                (assign, all),
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if matches!(scenario, LootScenario::Handle) {
            quick_loot_handle_click(
                &owner,
                &mut admitted,
                &harness.pool,
                corpse_id,
                &items,
                assign,
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if matches!(scenario, LootScenario::BundleFrame) {
            use crate::durability::item_loop_move::{QuickLootCommand, QuickLootInput};
            use crate::foundation::{CommandId, CommandRef};

            let [first, second] = items.as_slice() else {
                return Err("expected two loot stacks".into());
            };
            let native = generation.native_gameplay().ok_or("native content")?;
            let bundle = super::qn1_elemental_world_pin_fixtures::world(native, false)?;
            let bundle_frame = bundle.frame_binding_digest(world);
            assert_ne!(bundle_frame, frame_digest);
            let sql_bundle_frame: Vec<u8> =
                sqlx::query_scalar("SELECT game_elemental_bundle_frame($1,$2)")
                    .bind(sqlx::types::Uuid::from_bytes(*world.as_bytes()))
                    .bind(bundle.map_revision())
                    .fetch_one(&harness.pool)
                    .await?;
            assert_eq!(sql_bundle_frame, bundle_frame);
            let cell: [u8; 10] =
                crate::durability::map_item_mint_audit::map_item_spatial_position(7, 0, 7)
                    .try_into()
                    .map_err(|_| "corpse cell")?;
            fixture_corpse(&harness.pool, corpse_id, cell, id(41), 11_000).await?;
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            let changed = sqlx::query(
                "UPDATE game_item_ground_locations
                SET map_revision=$2, native_room_placement_context=$3,
                    content_revision='sha256:'||encode($4,'hex')
                WHERE item_instance_id=encode($1,'hex')::uuid",
            )
            .bind(corpse_id.as_slice())
            .bind(crate::durability::map_item_mint_audit::map_revision_of(
                &bundle.map_revision_digest(),
            ))
            .bind(bundle_frame.as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .execute(&mut *tx)
            .await?;
            assert_eq!(changed.rows_affected(), 1);
            tx.commit().await?;
            let permit = owner
                .optional_spell_lane_permit()
                .await
                .ok_or("item permit")?;
            let click_wire = quick_loot_click_payload(std::num::NonZeroU64::MIN);
            let execute =
                async |number,
                       request: QuickLootRequest,
                       selected_corpse|
                       -> TestResult<Result<QuickLootResult, QuickLootRefusal>> {
                    let input = if request.action == QuickLootAction::Click {
                        QuickLootInput::Managed {
                            command_type: COMMAND_TYPE_QUICK_LOOT,
                            payload: &click_wire,
                            request: Some(request),
                        }
                    } else {
                        QuickLootInput::Legacy(request)
                    };
                    let reply = harness
                        .root
                        .commit_quick_loot(
                            &permit,
                            &authority,
                            &harness.node,
                            fence,
                            &NativeItemWeights(native),
                            QuickLootCommand {
                                command: CommandRef::new(
                                    admitted.game_session_id,
                                    CommandId::new(number).map_err(debug)?,
                                ),
                                cell,
                                loop_map_revision: Some(bundle.map_revision().into()),
                                premium: true,
                                input,
                                selected_corpse,
                                include_committed_corpse_count: false,
                            },
                        )
                        .await?;
                    match reply {
                        Ok(bytes) => Ok(Ok(decode_quick_loot_result(&bytes).map_err(debug)?)),
                        Err(refusal) => Ok(Err(refusal)),
                    }
                };
            assert_eq!(
                execute(1, assign, None).await?,
                Ok(QuickLootResult {
                    items: vec![],
                    committed_corpse_count: None
                })
            );
            let click = QuickLootRequest {
                corpse: Some(*first),
                ..request(QuickLootAction::Click)
            };
            let clicked = QuickLootResult {
                items: vec![QuickLootItemResult {
                    item: *first,
                    accepted: true,
                }],
                committed_corpse_count: None,
            };
            let selected = execute(2, click, Some(*first)).await?;
            let replay = execute(2, click, Some(*first)).await?;
            let bulk = execute(3, all, None).await?;
            assert_eq!(
                (selected, replay, bulk),
                (
                    Ok(clicked.clone()),
                    Ok(clicked),
                    Ok(QuickLootResult {
                        items: vec![QuickLootItemResult {
                            item: *second,
                            accepted: true
                        }],
                        committed_corpse_count: None
                    }),
                ),
            );
            assert_eq!(
                execute(4, all, None).await?,
                Ok(QuickLootResult {
                    items: vec![],
                    committed_corpse_count: None
                })
            );
            drop(permit);
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if matches!(scenario, LootScenario::Single) {
            let [sibling, selected] = items.as_slice() else {
                return Err("expected two loot stacks".into());
            };
            let near = crate::durability::map_item_mint_audit::map_item_spatial_position(7, 0, 7)
                .try_into()
                .map_err(|_| "near cell")?;
            let click = QuickLootRequest {
                corpse: Some(*selected),
                ..request(QuickLootAction::Click)
            };
            assert_eq!(
                wire_requests(&owner, &mut admitted, &[(1, assign)]).await?[0].0,
                CommandStatus::Accepted
            );
            fixture_corpse(&harness.pool, corpse_id, near, id(99), 0).await?;
            let refused = wire_requests(&owner, &mut admitted, &[(2, click)]).await?;
            assert_eq!(
                refused[0],
                (
                    CommandStatus::Accepted,
                    QuickLootResult {
                        items: vec![QuickLootItemResult {
                            item: *selected,
                            accepted: false,
                        }],
                        committed_corpse_count: None
                    },
                )
            );
            fixture_corpse(&harness.pool, corpse_id, near, id(41), 0).await?;
            let accepted = wire_requests(&owner, &mut admitted, &[(3, click)]).await?;
            assert_eq!(
                accepted[0],
                (
                    CommandStatus::Accepted,
                    QuickLootResult {
                        items: vec![QuickLootItemResult {
                            item: *selected,
                            accepted: true,
                        }],
                        committed_corpse_count: None
                    },
                )
            );
            let replay = owner
                .quick_loot(
                    admitted,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: 3,
                        item_fence: admitted.item_fence,
                    },
                    click,
                )
                .await;
            assert_eq!(replay, Some(accepted[0].clone()));
            let remaining: Vec<Vec<u8>> = sqlx::query_scalar(
                "SELECT uuid_send(item_instance_id) FROM game_item_corpse_container_entries
                 WHERE parent_item_instance_id=encode($1,'hex')::uuid",
            )
            .bind(corpse_id.as_slice())
            .fetch_all(&harness.pool)
            .await?;
            assert_eq!(remaining, vec![sibling.to_vec()]);
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if nested {
            quick_loot_nested(
                &owner,
                &mut admitted,
                &harness.pool,
                corpse_id,
                &items,
                assign,
                decay,
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if matches!(scenario, LootScenario::TargetFence) {
            session_fence::check_targets(
                &owner,
                admitted,
                &harness.pool,
                corpse_id,
                &items,
                assign,
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if let LootScenario::LostAck(version) = scenario {
            quick_loot_lost_ack(
                &owner,
                admitted,
                &harness.pool,
                corpse_id,
                &items,
                all,
                version,
            )
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        let mut plain = admitted;
        plain.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[6])
                .ok_or("plain capabilities")?;
        assert_eq!(
            wire_requests(&owner, &mut plain, &[(1, all)]).await?,
            vec![(
                CommandStatus::Rejected,
                QuickLootResult {
                    items: Vec::new(),
                    committed_corpse_count: None
                }
            )],
            "unselected capability cannot produce a successful mechanic result"
        );
        let selected = admitted.continuity.selected_capabilities;
        admitted.continuity = plain.continuity;
        admitted.continuity.selected_capabilities = selected;
        assert_eq!(
            wire_requests(
                &owner,
                &mut admitted,
                &[(
                    2,
                    QuickLootRequest {
                        category: Some(QuickLootCategory::Gold),
                        ..assign
                    }
                )]
            )
            .await?[0]
                .0,
            CommandStatus::Rejected,
            "free account cannot assign categories"
        );
        let click = QuickLootRequest {
            corpse: Some(corpse_id),
            ..request(QuickLootAction::Click)
        };
        let near: [u8; 10] =
            crate::durability::map_item_mint_audit::map_item_spatial_position(7, 0, 7)
                .try_into()
                .map_err(|_| "near cell")?;
        let far: [u8; 10] =
            crate::durability::map_item_mint_audit::map_item_spatial_position(9, 0, 7)
                .try_into()
                .map_err(|_| "far cell")?;
        if player_corpse {
            fixture_corpse(&harness.pool, corpse_id, near, id(41), 0).await?;
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE game_item_mint_receipts SET loot_table_family='PlayerDeath' WHERE item_instance_id=$1")
                .bind(sqlx::types::Uuid::from_bytes(corpse_id)).execute(&mut *tx).await?;
            tx.commit().await?;
            let replies = wire_requests(&owner, &mut admitted, &[(3, all), (4, click)]).await?;
            assert_eq!(
                replies[0],
                (
                    CommandStatus::Accepted,
                    QuickLootResult {
                        items: Vec::new(),
                        committed_corpse_count: pouch.then_some(0)
                    }
                )
            );
            assert_eq!(replies[1].0, CommandStatus::Accepted);
            assert_eq!(replies[1].1.items.len(), items.len());
            assert!(replies[1].1.items.iter().all(|item| item.accepted));
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        fixture_corpse(&harness.pool, corpse_id, far, id(41), 0).await?;
        assert_eq!(
            wire_requests(&owner, &mut admitted, &[(3, click)]).await?[0],
            (
                CommandStatus::Accepted,
                QuickLootResult {
                    items: Vec::new(),
                    committed_corpse_count: pouch.then_some(0)
                }
            ),
            "Click cannot reach a corpse two tiles away"
        );
        fixture_corpse(&harness.pool, corpse_id, near, id(99), 0).await?;
        let denied = wire_requests(&owner, &mut admitted, &[(4, click)]).await?;
        assert_eq!(denied[0].0, CommandStatus::Accepted);
        assert_eq!(denied[0].1.items.len(), items.len());
        assert!(
            denied[0].1.items.iter().all(|item| !item.accepted),
            "exclusive rights refuse every item without changing custody"
        );
        fixture_corpse(
            &harness.pool,
            corpse_id,
            near,
            if pouch { id(99) } else { id(41) },
            if pouch { 11_000 } else { 0 },
        )
        .await?;
        if !pouch {
            let reference = generation
                .native_gameplay()
                .and_then(|n| n.item_index())
                .and_then(|i| i.definition_ref("Item", "oteryn:item.tibia.i3031", "definition-r1"))
                .ok_or("coin definition ref")?
                .get();
            let filter = |action, mode| QuickLootRequest {
                filter_mode: Some(mode),
                filter_definition_ref: if matches!(
                    action,
                    QuickLootAction::FilterAdd | QuickLootAction::FilterRemove
                ) {
                    Some(reference)
                } else {
                    None
                },
                ..request(action)
            };
            let outcomes = wire_requests(
                &owner,
                &mut admitted,
                &[
                    (
                        5,
                        filter(QuickLootAction::FilterAdd, QuickLootFilterMode::Skip),
                    ),
                    (6, all),
                    (
                        7,
                        filter(QuickLootAction::FilterRemove, QuickLootFilterMode::Skip),
                    ),
                    (
                        8,
                        filter(QuickLootAction::FilterAdd, QuickLootFilterMode::Accept),
                    ),
                    (
                        9,
                        filter(QuickLootAction::FilterSelect, QuickLootFilterMode::Accept),
                    ),
                    (
                        10,
                        filter(QuickLootAction::FilterClear, QuickLootFilterMode::Accept),
                    ),
                    (11, all),
                ],
            )
            .await?;
            assert_eq!(outcomes.len(), 7);
            assert!(outcomes.iter().all(|r| r.0 == CommandStatus::Accepted));
            for index in [1, 6] {
                assert_eq!(outcomes[index].1.items.len(), items.len());
                assert!(
                    outcomes[index].1.items.iter().all(|item| !item.accepted),
                    "Loot All respects persisted skip/accept lists"
                );
            }
        }
        let loot_request = if pouch { all } else { click };
        if pouch {
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), admitted.game_session_id);
            assert!(
                owner
                    .session_premium_gate(admitted.game_session_id)
                    .await
                    .premium_current()
            );
            if matches!(scenario, LootScenario::PouchFulfilment) {
                pouch_fulfilment_cases(&owner, &mut admitted, &harness.pool).await?;
                drop(owner);
                drop(authority);
                drop(seal);
                return harness.cleanup().await;
            }
            assert_eq!(
                wire_requests(&owner, &mut admitted, &[(5, assign)]).await?[0].0,
                CommandStatus::Accepted
            );
            let weights = crate::gameplay_transport::item_ref_admission::NativeItemWeights(
                generation.native_gameplay().ok_or("native gameplay")?,
            );
            let coin_weight = weights
                .weight_of(&typed("oteryn:item.tibia.i3031"))
                .map_err(debug)?;
            fixture_overload_pouch(&harness.pool, Some(coin_weight)).await?;
            let heavy = wire_requests(&owner, &mut admitted, &[(6, all)]).await?;
            assert_eq!(heavy[0].0, CommandStatus::Accepted);
            assert_eq!(heavy[0].1.committed_corpse_count, Some(0));
            assert_eq!(heavy[0].1.items.len(), items.len());
            assert!(
                heavy[0].1.items.iter().all(|item| !item.accepted),
                "coin pouch contents still count against capacity"
            );
            fixture_overload_pouch(&harness.pool, None).await?;
        }
        let assignment_id = admitted.continuity.next_command_id;
        let loot_id = assignment_id + 1;
        let replies = wire_requests(
            &owner,
            &mut admitted,
            &[
                (
                    assignment_id,
                    QuickLootRequest {
                        category: if pouch {
                            Some(QuickLootCategory::Gold)
                        } else {
                            None
                        },
                        ..assign
                    },
                ),
                (loot_id, loot_request),
            ],
        )
        .await?;
        assert_eq!(replies.len(), 2);
        assert_eq!(
            replies[0],
            (
                CommandStatus::Accepted,
                QuickLootResult {
                    items: Vec::new(),
                    committed_corpse_count: None
                }
            )
        );
        assert_eq!(replies[1].0, CommandStatus::Accepted);
        assert_eq!(
            replies[1].1.items,
            items
                .iter()
                .enumerate()
                .map(|(index, item)| QuickLootItemResult {
                    item: *item,
                    accepted: index < 2
                })
                .collect::<Vec<_>>()
        );
        assert_eq!(replies[1].1.committed_corpse_count, pouch.then_some(1));
        let quantities:Vec<i64>=sqlx::query_scalar("SELECT i.quantity FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id) WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY i.quantity").bind(id(71).as_slice()).fetch_all(&harness.pool).await?;
        assert_eq!(
            quantities,
            if pouch {
                let mut counts = vec![20];
                counts.extend([100; 22]);
                counts
            } else {
                vec![20, 100]
            },
            "batch conserves and merges both stacks"
        );
        let command = UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: loot_id,
            item_fence: Some(fence),
        };
        assert_eq!(
            owner.quick_loot(admitted, command, loot_request).await,
            Some(replies[1].clone()),
            "lost acknowledgement replays exact outcome"
        );
        assert_eq!(
            owner
                .quick_loot(admitted, command, assign)
                .await
                .map(|r| r.0),
            Some(CommandStatus::Rejected),
            "changed intent conflicts"
        );
        if !pouch {
            assert_eq!(
                owner
                    .quick_loot(
                        admitted,
                        UseCommand {
                            command_id: 40,
                            ..command
                        },
                        QuickLootRequest {
                            category: Some(QuickLootCategory::Gold),
                            ..assign
                        }
                    )
                    .await
                    .map(|r| r.0),
                Some(CommandStatus::Rejected),
                "category sorting requires Premium"
            );
        }
        let stale = crate::durability::item_transfer::CurrentCharacterItemFence {
            connection_generation: crate::foundation::ConnectionGeneration::new(
                fence.connection_generation.get() + 1,
            )
            .map_err(debug)?,
            ..fence
        };
        assert_eq!(
            owner
                .quick_loot(
                    admitted,
                    UseCommand {
                        command_id: 9,
                        item_fence: Some(stale),
                        ..command
                    },
                    all
                )
                .await
                .map(|r| r.0),
            Some(CommandStatus::Rejected)
        );
        let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_quick_loot_receipts")
            .fetch_one(&harness.pool)
            .await?;
        assert_eq!(
            receipts,
            if pouch { 6 } else { 11 },
            "stale and conflicting commands write nothing"
        );
        if !pouch {
            let mut tx = harness.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO game_character_quick_loot_filters(character_id,accepted,item_production_key) SELECT encode($1,'hex')::uuid,false,'oteryn:item.tibia.i'||(500000+n)::text FROM generate_series(1,2048) n").bind(id(41).as_slice()).execute(&mut *tx).await?;
            tx.commit().await?;
            let reference = generation
                .native_gameplay()
                .and_then(|n| n.item_index())
                .and_then(|i| i.definition_ref("Item", "oteryn:item.tibia.i3031", "definition-r1"))
                .ok_or("coin ref")?
                .get();
            let command_id = admitted.continuity.next_command_id;
            let result = wire_requests(
                &owner,
                &mut admitted,
                &[(
                    command_id,
                    QuickLootRequest {
                        filter_mode: Some(QuickLootFilterMode::Skip),
                        filter_definition_ref: Some(reference),
                        ..request(QuickLootAction::FilterAdd)
                    },
                )],
            )
            .await?;
            assert_eq!(
                result[0].0,
                CommandStatus::Rejected,
                "max+1 filter definition is refused"
            );
            let count: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_character_quick_loot_filters")
                    .fetch_one(&harness.pool)
                    .await?;
            assert_eq!(
                count, 2048,
                "full list reloads without truncation or mutation"
            );
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), admitted.game_session_id);
            quick_loot_destination_management(&owner, &mut admitted, &harness.pool).await?;
            equip_quiver_via_wire(&owner, admitted, &harness.pool).await?;
        }
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "Reuse the composed loot fixture and its exact minted body and child"
)]
async fn bakragore_child(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    corpse: [u8; 16],
    child: [u8; 16],
    definition: TypedDefinitionRef,
    nested: bool,
    assign: QuickLootRequest,
) -> TestResult {
    use crate::durability::item_transfer::{
        ItemTransferDestination, ItemTransferError, ItemTransferOutcome, ItemTransferRequest,
    };
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::item_ref_admission::generation_item_facts;

    let fence = admitted.item_fence.ok_or("Bakragore pickup fence")?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let weights = NativeItemWeights(native);
    let item = generation_item_facts(native, &definition).map_err(debug)?;
    let backpack = owner
        .root
        .read_character_backpack(owner.character, fence.character_id)
        .await?
        .ok_or("main backpack")?;
    let backpack = generation_item_facts(native, &backpack.backpack.definition).map_err(debug)?;
    let transfer = |command| ItemTransferRequest {
        command,
        source_item_instance_id: child,
        weight_generation_digest: weights.generation_digest(),
        destination: ItemTransferDestination::MainBackpack,
        item: item.clone(),
        backpack: Some(backpack.clone()),
        content_revision: "content-1".into(),
        ruleset_revision: "ruleset-1".into(),
        sim_revision: "sim-1".into(),
    };
    let custody = async || -> TestResult<(i64, i64, i64)> {
        Ok(sqlx::query_as("SELECT
            (SELECT count(*) FROM game_item_corpse_container_entries WHERE item_instance_id=encode($1,'hex')::uuid AND parent_item_instance_id=encode($2,'hex')::uuid),
            (SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid AND parent_item_instance_id=encode($3,'hex')::uuid),
            (SELECT count(*) FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid AND parent_item_instance_id=encode($4,'hex')::uuid)")
            .bind(child.as_slice()).bind(corpse.as_slice()).bind(id(70).as_slice()).bind(id(71).as_slice())
            .fetch_one(&h.pool).await?)
    };
    let click = QuickLootRequest {
        corpse: Some(corpse),
        ..request(QuickLootAction::Click)
    };
    if nested {
        assert_eq!(
            wire_requests(owner, admitted, &[(1, assign)]).await?[0].0,
            CommandStatus::Accepted
        );
    }
    for (command, witnessed) in [(2, false), (3, true)] {
        let mut tx = h.pool.begin().await?;
        // Isolate the source eligibility invariant. Both physical mint receipts and
        // their same-transaction linkage came from the real MINT owner above.
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE game_item_mint_receipts SET corpse_top_damage_character_id=NULL,
                     materialized_at=floor(extract(epoch FROM clock_timestamp())*1000)::bigint
                     WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(corpse.as_slice())
        .execute(&mut *tx)
        .await?;
        if witnessed {
            sqlx::query("INSERT INTO game_source_corpse_mints(transaction_id,item_instance_id,proof,binding,created_xact_id)
                         SELECT r.transaction_id,r.item_instance_id,p.bytes,sha256(p.bytes),r.created_xact_id
                         FROM game_item_mint_receipts r CROSS JOIN LATERAL
                              (SELECT convert_to(jsonb_build_object(
                                  'schema','OTERYN_SOURCE_CORPSE_MINT/v1','creature_key','oteryn:creature.bakragore',
                                  'has_reward_damage_credit',false,
                                  'bakragore_loot',jsonb_build_object('essences',1,'chance_roll',1,'selection_roll',1,'source_item',43895)
                              )::text,'UTF8') AS bytes) p
                         WHERE r.item_instance_id=encode($1,'hex')::uuid")
                .bind(corpse.as_slice()).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        if nested {
            let response = wire_requests(owner, admitted, &[(command, click)]).await?;
            assert_eq!(
                response,
                vec![(
                    CommandStatus::Accepted,
                    QuickLootResult {
                        items: vec![QuickLootItemResult {
                            item: child,
                            accepted: witnessed
                        }],
                        committed_corpse_count: None
                    }
                )]
            );
        } else {
            let command = CommandRef::new(
                fence.game_session_id,
                CommandId::new(command).map_err(debug)?,
            );
            let frozen = owner
                .root
                .freeze_item_transfer(
                    owner.character,
                    owner.holder,
                    fence,
                    transfer(command),
                    &weights,
                )
                .await;
            if witnessed {
                assert!(
                    frozen.is_ok(),
                    "the witnessed Bakragore child is eligible for TRANSFER"
                );
                let mut frozen = frozen.map_err(debug)?;
                let permit = owner
                    .optional_spell_lane_permit()
                    .await
                    .ok_or("pickup permit")?;
                let committed = owner
                    .root
                    .commit_item_transfer(
                        &permit,
                        owner.character,
                        owner.holder,
                        fence,
                        &mut frozen,
                        &weights,
                    )
                    .await;
                assert!(
                    matches!(committed, Ok(ItemTransferOutcome::Committed(_))),
                    "{committed:?}"
                );
            } else {
                assert!(matches!(
                    frozen,
                    Err(ItemTransferError::Unavailable(
                        crate::durability::DurabilityError::InvalidStoredState
                    ))
                ));
            }
        }
        assert_eq!(
            custody().await?,
            match (witnessed, nested) {
                (false, _) => (1, 0, 0),
                (true, false) => (0, 1, 0),
                (true, true) => (0, 0, 1),
            }
        );
    }
    Ok(())
}

async fn quick_loot_lost_ack(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    pool: &sqlx::PgPool,
    corpse: [u8; 16],
    items: &[[u8; 16]],
    request: QuickLootRequest,
    version: Option<QuickLootTargetVersion>,
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::{
        connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted},
        quick_loot::QUICK_LOOT_LOST_ACK,
        session_ingress::UseReceipt,
    };
    use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command};
    use tokio::io::AsyncWriteExt;

    let near = crate::durability::map_item_mint_audit::map_item_spatial_position(7, 0, 7)
        .try_into()
        .map_err(|_| "near cell")?;
    fixture_corpse(pool, corpse, near, id(41), 0).await?;
    let command_id = admitted.continuity.next_command_id;
    let (kind, payload) = match version {
        Some(version) => (
            COMMAND_TYPE_QUICK_LOOT_V2,
            encode_quick_loot_target_request(version, &request),
        ),
        None => (COMMAND_TYPE_QUICK_LOOT, encode_quick_loot_request(&request)),
    };
    let payload = payload.map_err(debug)?;
    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id,
            command_type: kind,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    crate::gameplay_transport::tcp_tls::write_frame(&mut client, &frame).await?;
    client.shutdown().await?;
    let end = QUICK_LOOT_LOST_ACK
        .scope(
            (),
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
        )
        .await;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("lost quick-loot acknowledgement ended with {end:?}").into());
    };
    let reference = CommandRef::new(
        lost.game_session_id,
        CommandId::new(command_id).map_err(debug)?,
    );
    let receipt_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_quick_loot_receipts WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2",
    )
    .bind(lost.game_session_id.as_bytes().as_slice())
    .bind(i64::try_from(command_id)?)
    .fetch_one(pool)
    .await?;
    assert_eq!(
        receipt_count, 1,
        "the committed command has one durable receipt"
    );
    let ingress = &owner.states.command_ingress;
    assert!(ingress.pending_reconciliation(reference));
    let (pending, original, receipt) = ingress
        .pending_use_receipt(lost.game_session_id, lost.item_fence)
        .flatten()
        .ok_or("one outstanding quick-loot receipt")?;
    assert_eq!(pending, reference);
    assert_eq!(original, payload);
    assert!(matches!(receipt, UseReceipt::QuickLoot { command_type } if command_type == kind));

    owner.root.await_ready().await?;
    assert_eq!(
        owner
            .lose_control_for_cause(lost, std::time::Duration::ZERO, None)
            .await,
        crate::gameplay_transport::connection::ControlLossResult::Recorded
    );
    let (resumed, replay) = super::item_mutation_receipt::resume_replay_command(
        owner,
        lost,
        reference,
        kind,
        &payload,
        admitted.continuity.server_sequence,
    )
    .await?;
    assert_eq!(resumed.continuity.next_command_id, command_id + 1);
    assert!(
        ingress
            .pending_use_receipt(resumed.game_session_id, resumed.item_fence)
            .is_some_and(|pending| pending.is_none())
    );
    let result = decode_quick_loot_result(&replay).map_err(debug)?;
    assert_eq!(result.items.len(), items.len());
    assert!(result.items.iter().all(|item| item.accepted));
    let moved: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_container_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid AND uuid_send(item_instance_id)=ANY($2::bytea[])",
    )
    .bind(id(70).as_slice())
    .bind(items.iter().map(|item| item.to_vec()).collect::<Vec<_>>())
    .fetch_one(pool)
    .await?;
    assert_eq!(
        moved,
        i64::try_from(items.len())?,
        "each item moved exactly once"
    );
    eprintln!("QUICK_LOOT_LOST_ACK_OK");
    Ok(())
}

async fn quick_loot_handle_click(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    pool: &sqlx::PgPool,
    corpse: [u8; 16],
    items: &[[u8; 16]],
    assign: QuickLootRequest,
) -> TestResult {
    use crate::gameplay_transport::item_view::ItemKey;
    let [sibling, selected] = items else {
        return Err("expected two loot stacks".into());
    };
    let near = crate::durability::map_item_mint_audit::map_item_spatial_position(7, 0, 7)
        .try_into()
        .map_err(|_| "near cell")?;
    fixture_corpse(pool, corpse, near, id(41), 0).await?;
    assert_eq!(
        wire_requests(owner, admitted, &[(1, assign)]).await?[0].0,
        CommandStatus::Accepted
    );
    let remaining = || {
        sqlx::query_scalar::<_, Vec<u8>>(
            "SELECT uuid_send(item_instance_id) FROM game_item_corpse_container_entries
             WHERE parent_item_instance_id=encode($1,'hex')::uuid ORDER BY placement_ordinal",
        )
        .bind(corpse.as_slice())
        .fetch_all(pool)
    };
    let before = remaining().await?;
    assert_eq!(before.len(), 2);
    let corpse_actor = {
        let mut runtime = owner.runtime.lock().await;
        let actor = runtime
            .admit_source_pinned_lab_creature(
                MovementLocalPosition {
                    x: 7,
                    y: 0,
                    floor: 7,
                },
                "fixture:quick-loot-handle-corpse",
                1,
            )
            .map_err(debug)?;
        runtime
            .commit_monster_lab_damage(actor, b"quick-loot-handle-corpse", 1)
            .map_err(debug)?;
        {
            let mut death = runtime.borrow_combat_death();
            oteryn_gameplay_entities::project_fixed_one_creature_death(&mut death, actor)
                .map_err(debug)?;
        }
        runtime
            .bind_corpse_item(
                actor,
                corpse,
                "Item",
                "oteryn:item.tibia.i5973",
                "definition-r1",
            )
            .map_err(debug)?;
        actor
    };
    admitted.continuity.item_view.open_corpse =
        Some(ItemKey::Entity(corpse_actor.corpse_identity()));
    let (invalid, root, handle, status, result) = quick_loot_live_click(owner, admitted).await?;
    assert!(invalid.get() > handle.get());
    assert_ne!(root, handle);
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(
        decode_quick_loot_result(&result).map_err(debug)?.items,
        vec![QuickLootItemResult {
            item: *selected,
            accepted: true
        }]
    );
    assert_eq!(remaining().await?, vec![sibling.to_vec()]);
    let click = quick_loot_click_payload(handle);
    assert_eq!(
        quick_loot_raw_wire(owner, admitted, 4, &click).await?,
        (CommandStatus::DuplicateReplay, result),
        "the raw command replays after its handle leaves the view",
    );
    assert_eq!(remaining().await?, vec![sibling.to_vec()]);
    let destination: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(parent_item_instance_id) FROM game_item_nested_entries
         WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(selected.as_slice())
    .fetch_one(pool)
    .await?;
    assert_eq!(destination, id(71).to_vec());
    Ok(())
}

fn quick_loot_click_payload(handle: oteryn_protocol_oteryn::item_view::ItemHandle) -> Vec<u8> {
    let mut payload = vec![0x08, QuickLootAction::Click as u8, 0x12, 8];
    payload.extend(handle.get().to_le_bytes());
    payload
}

async fn quick_loot_live_click(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult<(
    oteryn_protocol_oteryn::item_view::ItemHandle,
    oteryn_protocol_oteryn::item_view::ItemHandle,
    oteryn_protocol_oteryn::item_view::ItemHandle,
    CommandStatus,
    Vec<u8>,
)> {
    use crate::foundation::{MessageType, decode_wire_envelope};
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use oteryn_protocol_oteryn::item_view::{STATE_DOMAIN_OPEN_CONTAINER, decode_open_container};
    use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn read_frame(stream: &mut tokio::io::DuplexStream) -> TestResult<Vec<u8>> {
        let length = stream.read_u32().await? as usize;
        let mut frame = vec![0; length];
        stream.read_exact(&mut frame).await?;
        Ok(frame)
    }

    let original = *admitted;
    let generation = admitted.continuity.connection_generation;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let client_work = async {
        let (root, selected_handle, last) = loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() != MessageType::SnapshotChunk {
                continue;
            }
            let (_, domains) =
                oteryn_protocol_oteryn::decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
            let Some(domain) = domains
                .into_iter()
                .find(|domain| domain.domain_id == STATE_DOMAIN_OPEN_CONTAINER)
            else {
                continue;
            };
            let open = decode_open_container(domain.payload).map_err(debug)?;
            let root = open.container_handle.ok_or("live corpse handle")?;
            let selected_handle = open.entries.get(1).ok_or("live selected entry")?.handle;
            let last = open
                .entries
                .iter()
                .map(|entry| entry.handle)
                .chain([root])
                .map(|handle| handle.get())
                .max()
                .ok_or("live handle bound")?;
            break (root, selected_handle, last);
        };
        let unknown =
            oteryn_protocol_oteryn::item_view::ItemHandle::new(last + 1).ok_or("unknown handle")?;
        let commands = [(2, unknown), (3, root), (4, selected_handle)];
        let mut accepted = None;
        for (command_id, handle) in commands {
            let payload = quick_loot_click_payload(handle);
            let command = encode_client_command(
                generation,
                &ClientCommandValue {
                    command_id,
                    command_type: COMMAND_TYPE_QUICK_LOOT,
                    payload: &payload,
                },
            )
            .map_err(debug)?;
            crate::gameplay_transport::tcp_tls::write_frame(&mut client, &command).await?;
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() != MessageType::CommandResult {
                    continue;
                }
                let reply = oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                    .map_err(debug)?;
                if reply.command_id != command_id {
                    continue;
                }
                if command_id < 4 {
                    assert_eq!(reply.status, CommandStatus::Rejected);
                    assert_eq!(
                        oteryn_protocol_oteryn::quick_loot::decode_quick_loot_refusal(
                            reply.payload
                        )
                        .map_err(debug)?,
                        oteryn_protocol_oteryn::quick_loot::QuickLootRefusal::InvalidRequest,
                    );
                } else {
                    accepted = Some((reply.status, reply.payload.to_vec()));
                }
                break;
            }
        }
        client.shutdown().await?;
        let (status, payload) = accepted.ok_or("live click result")?;
        Ok::<_, Box<dyn std::error::Error>>((unknown, root, selected_handle, status, payload))
    };
    let server_work = serve_admitted(&mut server, original, owner, IDLE_LIVENESS);
    let (client_result, end) = tokio::join!(client_work, server_work);
    match end {
        ConnectionEnd::AdmittedThenDisconnected(current)
        | ConnectionEnd::AdmittedThenClosed(current, _) => *admitted = current,
        other => return Err(format!("live quick loot stream ended: {other:?}").into()),
    }
    client_result
}

async fn quick_loot_raw_wire(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    command_id: u64,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    use crate::foundation::{MessageType, decode_wire_envelope};
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let frame = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id,
            command_type: COMMAND_TYPE_QUICK_LOOT,
            payload,
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    crate::gameplay_transport::tcp_tls::write_frame(&mut client, &frame).await?;
    client.shutdown().await?;
    let end = serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS).await;
    drop(server);
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    if let ConnectionEnd::AdmittedThenDisconnected(current)
    | ConnectionEnd::AdmittedThenClosed(current, _) = end
    {
        *admitted = current;
    }
    let mut cursor = 0;
    while cursor < output.len() {
        let length = u32::from_be_bytes(
            output
                .get(cursor..cursor + 4)
                .ok_or("command result frame")?
                .try_into()?,
        ) as usize;
        let envelope = decode_wire_envelope(
            output
                .get(cursor + 4..cursor + 4 + length)
                .ok_or("complete command result frame")?,
        )
        .map_err(debug)?;
        cursor += length + 4;
        if envelope.message_type() == MessageType::CommandResult {
            let reply =
                oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(reply.command_id, command_id);
            return Ok((reply.status, reply.payload.to_vec()));
        }
    }
    Err("missing command result".into())
}

async fn quick_loot_nested(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    pool: &sqlx::PgPool,
    corpse: [u8; 16],
    items: &[[u8; 16]],
    assign: QuickLootRequest,
    decay: bool,
) -> TestResult {
    let [direct, outer, inner, nested] = items else {
        return Err("expected four loot mints".into());
    };
    let assigned = wire_requests(owner, admitted, &[(1, assign)]).await?;
    assert_eq!(assigned[0].0, CommandStatus::Accepted);
    sqlx::query("INSERT INTO game_character_quick_loot_filters(character_id,accepted,item_production_key) VALUES(encode($1,'hex')::uuid,false,'oteryn:item.tibia.i2854')")
        .bind(id(41).as_slice()).execute(pool).await?;

    if !decay {
        quick_loot_postorder_bounds(pool, corpse).await?;
    }
    let near = crate::durability::map_item_mint_audit::map_item_spatial_position(7, 0, 7)
        .try_into()
        .map_err(|_| "near cell")?;
    let loot = request(QuickLootAction::LootAll);
    fixture_corpse(pool, corpse, near, id(99), 0).await?;
    let denied = wire_requests(owner, admitted, &[(2, loot)]).await?;
    assert_eq!(denied[0].0, CommandStatus::Accepted);
    assert!(denied[0].1.items.iter().all(|item| !item.accepted));
    assert!(
        denied[0].1.items.iter().any(|item| item.item == *nested),
        "a nested coin is reported as refused while the corpse is exclusive"
    );
    let parent: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(parent_item_instance_id) FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(nested.as_slice()).fetch_one(pool).await?;
    assert_eq!(parent.as_slice(), inner);

    fixture_corpse(pool, corpse, near, id(41), 0).await?;
    let fence = admitted.item_fence.ok_or("item fence")?;
    let schedule = owner
        .root
        .read_scoped_corpse_decay_schedule(owner.character, fence.runtime_scope)
        .await?;
    assert!(
        schedule
            .corpses
            .iter()
            .any(|entry| entry.corpse_item_instance_id == corpse)
    );

    sqlx::query("UPDATE game_character_quick_loot_filters SET item_production_key='oteryn:item.tibia.i3031' WHERE character_id=encode($1,'hex')::uuid AND NOT accepted")
        .bind(id(41).as_slice()).execute(pool).await?;
    let skipped = wire_requests(owner, admitted, &[(3, loot)]).await?;
    assert_eq!(skipped[0].0, CommandStatus::Accepted);
    assert!(
        skipped[0].1.items.iter().all(|item| !item.accepted),
        "moving a bag must not bypass its contents' filter"
    );

    if decay {
        let lifetime: i64 = sqlx::query_scalar(
            "SELECT game_corpse_retirement_deadline(item_instance_id) - materialized_at
             FROM game_item_mint_receipts WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(corpse.as_slice())
        .fetch_one(pool)
        .await?;
        fixture_corpse(pool, corpse, near, id(41), lifetime + 1).await?;
        owner
            .states
            .spell_states
            .lock()
            .await
            .next_item_deadline_pass_us = 0;
        owner.drain_source_item_deadlines().await;
        let terminal_ready: bool =
            sqlx::query_scalar("SELECT game_corpse_terminal_stage_ready(encode($1,'hex')::uuid)")
                .bind(corpse.as_slice())
                .fetch_one(pool)
                .await?;
        assert!(
            terminal_ready,
            "the Item clock must commit the terminal corpse stage"
        );
        owner.drain_corpse_deadlines().await;
        let remaining = owner
            .root
            .read_scoped_corpse_decay_schedule(owner.character, fence.runtime_scope)
            .await?;
        assert!(
            remaining
                .corpses
                .iter()
                .all(|entry| entry.corpse_item_instance_id != corpse),
            "the production decay clock must remove a corpse with skipped nested loot"
        );
        let receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_item_decay_retire_receipts
             WHERE corpse_item_instance_id=encode($1,'hex')::uuid AND cause_kind='CORPSE_DECAY'",
        )
        .bind(corpse.as_slice())
        .fetch_one(pool)
        .await?;
        assert_eq!(receipts, i64::try_from(items.len() + 1)?);
        for (item, parent) in [(nested, inner), (inner, outer)] {
            let envelope: Vec<u8> = sqlx::query_scalar(
                "SELECT a.envelope FROM game_item_decay_retire_receipts r
                 JOIN game_item_audit_outbox a USING(event_id,transaction_id)
                 WHERE r.item_instance_id=encode($1,'hex')::uuid AND r.cause_kind='CORPSE_DECAY'",
            )
            .bind(item.as_slice())
            .fetch_one(pool)
            .await?;
            let (_, retirement) =
                crate::durability::item_decay_retire_audit::decode_decay_retire_envelope(&envelope)
                    .map_err(debug)?;
            let edge = retirement
                .ground_container_entry
                .ok_or("nested retirement audit edge")?;
            assert_eq!(edge.parent_item_instance_id.as_slice(), parent);
            assert_eq!(
                edge.tree_root_item_instance_id.as_deref(),
                Some(corpse.as_slice())
            );
        }
        return Ok(());
    }

    sqlx::query("UPDATE game_character_quick_loot_filters SET item_production_key='oteryn:item.tibia.i2854' WHERE character_id=encode($1,'hex')::uuid AND NOT accepted")
        .bind(id(41).as_slice()).execute(pool).await?;
    let p = sqlx::raw_sql(
        "CREATE FUNCTION fixture_fail_nested_quick_loot() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
           IF NEW.command_id=21 AND EXISTS(
             SELECT 1 FROM game_item_loop_move_receipts r JOIN game_item_loop_move_lines l USING(transaction_id)
             WHERE r.game_session_id=NEW.game_session_id AND r.command_id=NEW.command_id
               AND r.quick_loot_ordinal=2 AND l.from_kind=5
           ) THEN
             RAISE EXCEPTION 'fixture abort after the nested item write';
           END IF;
           RETURN NEW;
         END $$;
         CREATE TRIGGER fixture_fail_nested_quick_loot BEFORE INSERT ON game_quick_loot_receipts
         FOR EACH ROW EXECUTE FUNCTION fixture_fail_nested_quick_loot()",
    );
    p.execute(pool).await?;
    let failed = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: 21,
        item_fence: Some(fence),
    };
    assert_eq!(owner.quick_loot(*admitted, failed, loot).await, None);
    let rolled_back: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(parent_item_instance_id) FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    ).bind(nested.as_slice()).fetch_one(pool).await?;
    assert_eq!(rolled_back.as_slice(), inner);
    let move_count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_item_loop_move_receipts WHERE command_id=21")
            .fetch_one(pool)
            .await?;
    assert_eq!(move_count, 0);

    let replies = wire_requests(owner, admitted, &[(4, loot)]).await?;
    assert_eq!(replies[0].0, CommandStatus::Accepted);
    assert_eq!(
        replies[0].1.items,
        [
            (*direct, true),
            (*nested, true),
            (*inner, false),
            (*outer, false)
        ]
        .map(|(item, accepted)| QuickLootItemResult { item, accepted }),
        "Loot All takes both coins and leaves the skipped bags in the corpse",
    );
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: 4,
        item_fence: Some(fence),
    };
    assert_eq!(
        owner.quick_loot(*admitted, command, loot).await,
        Some(replies[0].clone())
    );
    let corpse_items = owner
        .root
        .read_corpse_contents(owner.character, corpse)
        .await?
        .ok_or("corpse contents")?;
    assert_eq!(
        corpse_items
            .iter()
            .map(|entry| entry.item.item_instance_id)
            .collect::<Vec<_>>(),
        [*outer]
    );
    assert!(
        owner
            .root
            .read_item_source_location(owner.character, *direct)
            .await?
            .is_none()
    );
    let after = owner
        .root
        .read_scoped_corpse_decay_schedule(owner.character, fence.runtime_scope)
        .await?;
    assert_eq!(after.corpses, schedule.corpses);
    let target = owner
        .root
        .read_item_loop_container(owner.character, fence.character_id, id(71))
        .await?
        .ok_or("loot destination")?;
    assert_eq!(target.parent, Some(id(70)));
    let mut quantities: Vec<_> = target
        .entries
        .iter()
        .map(|entry| entry.item.quantity)
        .collect();
    quantities.sort_unstable();
    assert_eq!(quantities, [20, 100]);
    assert!(
        target
            .entries
            .iter()
            .any(|entry| entry.item.item_instance_id == *nested)
    );
    let proofs: Vec<(i16, i16)> = sqlx::query_as(
        "SELECT r.quick_loot_ordinal,l.from_kind
           FROM game_item_loop_move_receipts r
           JOIN game_item_loop_move_lines l USING (transaction_id)
          WHERE r.command_id=$1::text::numeric AND l.from_kind=5 ORDER BY r.quick_loot_ordinal",
    )
    .bind(command.command_id.to_string())
    .fetch_all(pool)
    .await?;
    assert_eq!(
        proofs,
        [(1, 5), (2, 5)],
        "both moves have one corpse-source proof after replay"
    );

    let parent: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(parent_item_instance_id) FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(inner.as_slice()).fetch_one(pool).await?;
    assert_eq!(parent.as_slice(), outer);
    sqlx::query(
        "DELETE FROM game_character_quick_loot_filters WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .execute(pool)
    .await?;
    let emptied = wire_requests(owner, admitted, &[(5, loot)]).await?;
    assert_eq!(emptied[0].0, CommandStatus::Accepted);
    assert_eq!(
        emptied[0].1.items,
        [*inner, *outer].map(|item| QuickLootItemResult {
            item,
            accepted: true
        }),
        "each bag moves after its last child",
    );
    Ok(())
}

// The extra rows are only a stress fixture for the query used by the command.
async fn quick_loot_postorder_bounds(pool: &sqlx::PgPool, corpse: [u8; 16]) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::raw_sql(
        "SET LOCAL session_replication_role=replica;
         CREATE TEMP TABLE fixture_loot_tree ON COMMIT DROP AS
         SELECT n, game_character_uuid_v7() AS id, game_character_uuid_v7() AS mint_transaction
         FROM generate_series(1,1309) n;",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
         SELECT id,encode($1,'hex')::uuid,'Item','oteryn:item.tibia.i2854','definition-r1',1,1,mint_transaction FROM fixture_loot_tree",
    ).bind(id(42).as_slice()).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_item_corpse_container_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
         SELECT id,encode($1,'hex')::uuid,encode($2,'hex')::uuid,CASE WHEN n=1301 THEN 11 ELSE n+2 END,mint_transaction
         FROM fixture_loot_tree WHERE n<=8 OR n=1301",
    ).bind(id(42).as_slice()).bind(corpse.as_slice()).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
         SELECT child.id,encode($1,'hex')::uuid,parent.id,CASE WHEN child.n>1301 THEN 1 ELSE (child.n-1)%8+1 END,child.mint_transaction
         FROM fixture_loot_tree child JOIN fixture_loot_tree parent
           ON parent.n=CASE WHEN child.n>1301 THEN child.n-1 ELSE (child.n-1)/8 END
         WHERE child.n<>1301",
    ).bind(id(42).as_slice()).execute(&mut *tx).await?;
    let traverse = "SELECT item FROM game_corpse_loot_postorder(encode($1,'hex')::uuid,$2) ORDER BY visit_ordinal";
    let limit = oteryn_gameplay_items::quick_loot::MAX_TRANSFERS_PER_COMMAND;
    let limited: Vec<sqlx::types::Uuid> = sqlx::query_scalar(traverse)
        .bind(corpse.as_slice())
        .bind(i32::try_from(limit)?)
        .fetch_all(&mut *tx)
        .await?;
    let full: Vec<sqlx::types::Uuid> = sqlx::query_scalar(traverse)
        .bind(corpse.as_slice())
        .bind(4097_i32)
        .fetch_all(&mut *tx)
        .await?;
    let depth_edges: Vec<sqlx::types::Uuid> =
        sqlx::query_scalar("SELECT id FROM fixture_loot_tree WHERE n>=1308 ORDER BY n")
            .fetch_all(&mut *tx)
            .await?;
    assert!(full.contains(&depth_edges[0]));
    assert!(!full.contains(&depth_edges[1]));
    assert_eq!(limited.len(), limit);
    assert_eq!(limited, full[..limit]);
    tx.rollback().await?;
    Ok(())
}

async fn quick_loot_suspended_featherweight(
    owner: &mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    pool: &sqlx::PgPool,
    corpse: [u8; 16],
    items: &[[u8; 16]],
    cutoff: bool,
) -> TestResult {
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native")?;
    let item_fence = admitted.item_fence.ok_or("item fence")?;
    let weights = NativeItemWeights(native).with_wheel(owner.premium_coordinator);
    // The entry-room fixture does not offer the bundle-world capacity display.
    let (capacity, carried) = owner
        .root
        .read_inventory_capacity(owner.character, owner.holder, item_fence, None, &weights)
        .await
        .map_err(debug)?
        .ok_or("base capacity")?;
    let free = capacity.saturating_sub(carried);
    let gold_ingot = "oteryn:item.tibia.i9058";
    let weight = |key: &str| {
        weights
            .weight_of(&TypedDefinitionRef {
                family: "Item".into(),
                production_key: key.into(),
                revision_ref: "definition-r1".into(),
            })
            .map(u64::from)
            .map_err(debug)
    };
    let ingot_weight = weight(gold_ingot)?;
    let fillers = [
        (gold_ingot, free / ingot_weight),
        (
            PLATINUM_COIN,
            (free % ingot_weight) / weight(PLATINUM_COIN)?,
        ),
    ];
    // Ingots supply the bulk weight within the backpack's slot count.
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let mut ordinal = 2_i64;
    for (key, mut units) in fillers {
        while units > 0 {
            let count = units.min(u64::from(
                oteryn_gameplay_items::item_transfer::GAMEITEM01_STACK_QUANTITY_MAX,
            ));
            sqlx::query(
                "WITH minted AS (
                    INSERT INTO game_item_instances(item_instance_id, world_id, definition_family,
                        definition_production_key, definition_revision_ref, quantity, lifecycle, minted_transaction_id)
                    VALUES(game_character_uuid_v7(), encode($1,'hex')::uuid, 'Item', $4,
                        'definition-r1', $5, 1, game_character_uuid_v7())
                    RETURNING item_instance_id, world_id, minted_transaction_id
                )
                INSERT INTO game_item_container_entries(character_id, parent_item_instance_id,
                    item_instance_id, world_id, placement_ordinal, placed_transaction_id)
                SELECT encode($2,'hex')::uuid, encode($3,'hex')::uuid,
                    item_instance_id, world_id, $6, minted_transaction_id FROM minted",
            )
            .bind(id(42).as_slice())
            .bind(id(41).as_slice())
            .bind(id(70).as_slice())
            .bind(key)
            .bind(i64::try_from(count)?)
            .bind(ordinal)
            .execute(&mut *tx)
            .await?;
            ordinal += 1;
            units -= count;
        }
    }
    sqlx::query("INSERT INTO game_item_imbuements(item_instance_id,slot,category,imbuement_key,imbuement_revision,tier,remaining_ms,applying_occurrence_id,applying_transaction_id) VALUES(encode($1,'hex')::uuid,0,8,'oteryn:imbuement.featherweight','r1',1,72000000,game_character_uuid_v7(),game_character_uuid_v7())")
        .bind(id(70).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;

    let session = admitted.game_session_id;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("current fence")?;
    if cutoff {
        owner.states.test_owner_time.store(
            owner.owner_now().get() + 1,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
    {
        let _permit = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("spell lane")?;
        assert!(
            owner
                .checkpoint_imbuement_equipment(actor, session, fence)
                .await
        );
    }
    if cutoff {
        use crate::durability::item_loop_move::QuickLootInput;
        use oteryn_gameplay_items::imbuement::IMBUEMENT_CHECKPOINT_INTERVAL_MS;
        use std::sync::atomic::Ordering::Relaxed;
        use std::time::Duration;

        let time = &owner.states.test_owner_time;
        time.fetch_add(IMBUEMENT_CHECKPOINT_INTERVAL_MS * 1_000 - 1, Relaxed);
        let mut lock = pool.begin().await?;
        sqlx::query("LOCK TABLE game_item_imbuements IN ACCESS EXCLUSIVE MODE")
            .execute(&mut *lock)
            .await?;
        let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *lock)
            .await?;
        let release_at_cutoff = async {
            loop {
                let waiting: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_stat_activity
                      WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid)))",
                )
                .bind(blocker)
                .fetch_one(pool)
                .await?;
                if waiting {
                    break;
                }
                tokio::task::yield_now().await;
            }
            time.fetch_add(1, Relaxed);
            lock.rollback().await
        };
        let loot = owner.execute_quick_loot(
            admitted,
            UseCommand {
                game_session_id: session,
                command_id: admitted.continuity.next_command_id,
                item_fence: admitted.item_fence,
            },
            QuickLootInput::Legacy(QuickLootRequest {
                corpse: Some(corpse),
                ..request(QuickLootAction::Click)
            }),
        );
        let (loot, released) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(loot, release_at_cutoff)
        })
        .await?;
        released?;
        let (status, result) = loot.ok_or("Quick Loot returned no result")?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            decode_quick_loot_result(&result).map_err(debug)?.items,
            items
                .iter()
                .map(|&item| QuickLootItemResult {
                    item,
                    accepted: false
                })
                .collect::<Vec<_>>(),
            "the durable positive remainder cannot let the overweight entries through",
        );
        return Ok(());
    }
    sqlx::raw_sql("CREATE FUNCTION quick_loot_checkpoint_failure() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'checkpoint failure'; END $$;
        CREATE CONSTRAINT TRIGGER quick_loot_checkpoint_failure AFTER INSERT ON game_item_imbuement_checkpoints DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION quick_loot_checkpoint_failure();")
        .execute(pool).await?;
    owner.clock_origin -= std::time::Duration::from_secs(2);
    {
        let _permit = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("spell lane")?;
        assert!(
            !owner
                .checkpoint_imbuement_equipment(actor, session, fence)
                .await
        );
    }
    let remaining: i64 = sqlx::query_scalar(
        "SELECT remaining_ms FROM game_item_imbuements WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(70).as_slice()).fetch_one(pool).await?;
    assert!(
        remaining > 0,
        "the failed checkpoint leaves a durable bonus"
    );
    let click = QuickLootRequest {
        corpse: Some(corpse),
        ..request(QuickLootAction::Click)
    };
    let all = request(QuickLootAction::LootAll);
    let first = admitted.continuity.next_command_id;
    let refused = QuickLootResult {
        items: items
            .iter()
            .map(|&item| QuickLootItemResult {
                item,
                accepted: false,
            })
            .collect(),
        committed_corpse_count: None,
    };
    assert_eq!(
        wire_requests(owner, &mut admitted, &[(first, click), (first + 1, all)]).await?,
        [
            (CommandStatus::Accepted, refused.clone()),
            (CommandStatus::Accepted, refused)
        ],
        "both loot actions must leave the overweight entries on the corpse"
    );

    sqlx::query("DROP TRIGGER quick_loot_checkpoint_failure ON game_item_imbuement_checkpoints")
        .execute(pool)
        .await?;
    {
        let _permit = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("spell lane")?;
        assert!(
            owner
                .checkpoint_imbuement_equipment(actor, session, fence)
                .await
        );
    }
    let next = admitted.continuity.next_command_id;
    assert_eq!(
        wire_requests(owner, &mut admitted, &[(next, click)]).await?,
        [(
            CommandStatus::Accepted,
            QuickLootResult {
                items: items
                    .iter()
                    .map(|&item| QuickLootItemResult {
                        item,
                        accepted: true
                    })
                    .collect(),
                committed_corpse_count: None
            }
        )],
        "once Featherweight recovers, both entries fit"
    );
    Ok(())
}

async fn quick_loot_destination_management(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    pool: &sqlx::PgPool,
) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let coin = id(119);
    // Crystal coins follow their Obtain category. Use gold with no matching
    // stack in the destination so this test can assert the physical parent.
    sqlx::raw_sql(sqlx::AssertSqlSafe(
        crate::durability::item_fee_burn::test_support::item(
            119,
            "oteryn:item.tibia.i3043",
            "definition-r1",
            1,
        ),
    ))
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id)
                 VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,20,encode($3,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(coin.as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 98, 607])
            .ok_or("quick loot destination capability")?;
    assert!(admitted.continuity.selected_capabilities.contains(607));
    let assign = QuickLootRequest {
        recipient: Some(QuickLootRecipient::Container),
        recipient_id: Some(id(71)),
        ..request(QuickLootAction::Assign)
    };
    let review = request(QuickLootAction::ReviewDestinations);
    let commands = [
        QuickLootRequest {
            action: QuickLootAction::AssignAllLoot,
            ..assign
        },
        review,
        QuickLootRequest {
            category: Some(QuickLootCategory::Boots),
            ..request(QuickLootAction::UnassignLoot)
        },
        QuickLootRequest {
            action: QuickLootAction::AssignObtain,
            category: Some(QuickLootCategory::Gold),
            ..assign
        },
        review,
        request(QuickLootAction::Distribute),
    ];
    // A fresh domain 9 snapshot allocates the backpack handle first.
    let backpack = std::num::NonZeroU64::new(admitted.continuity.item_view.handle_counter + 1)
        .ok_or("backpack handle")?;
    let commands: Vec<_> = commands
        .iter()
        .map(|request| {
            let payload = if request.action == QuickLootAction::Distribute {
                encode_quick_loot_view_request(request, backpack)
            } else {
                encode_quick_loot_request(request)
            }
            .map_err(debug)?;
            Ok((request.action.command_type(), payload))
        })
        .collect::<TestResult<_>>()?;
    let distribution_id = admitted.continuity.next_command_id + (commands.len() - 1) as u64;
    let (replies, _) =
        super::parameter_spell_fixtures::exchange(owner, admitted, &commands, false, false).await?;
    assert_eq!(replies.len(), commands.len());
    for ((kind, _), (status, _)) in commands.iter().zip(&replies) {
        assert_eq!(
            *status,
            CommandStatus::Accepted,
            "quick-loot command {kind}"
        );
    }
    let first = decode_quick_loot_destinations(&replies[1].1).map_err(debug)?;
    assert_eq!(first.loot.len(), QuickLootCategory::ALL.len() + 1);
    assert!(first.loot.iter().all(|r| r.recipient_id == Some(id(71))));
    let after = decode_quick_loot_destinations(&replies[4].1).map_err(debug)?;
    assert!(
        !after
            .loot
            .iter()
            .any(|r| r.category == Some(QuickLootCategory::Boots))
    );
    assert_eq!(after.obtain.len(), 1);
    assert_eq!(after.obtain[0].category, Some(QuickLootCategory::Gold));
    assert_eq!(after.obtain[0].recipient_id, Some(id(71)));
    // No item handle or client-supplied UUID is needed to find a saved bag.
    for (obtain, category, expected) in [
        (false, 0, Some(id(71))),
        (false, QuickLootCategory::Boots as u8, None),
        (true, QuickLootCategory::Gold as u8, Some(id(71))),
        (true, 0, None),
    ] {
        assert_eq!(
            owner.quick_loot_bag(*admitted, obtain, category).await,
            expected
        );
    }
    let distribution = decode_quick_loot_result(&replies[5].1).map_err(debug)?;
    assert!(distribution.items.contains(&QuickLootItemResult {
        item: coin,
        accepted: true
    }));
    let actual: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(parent_item_instance_id) FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(coin.as_slice()).fetch_one(pool).await?;
    assert_eq!(actual, id(71));
    // Keep the Channel's command cursor and resend the original command on the new stream.
    let (retry, _) = super::parameter_spell_fixtures::exchange_from(
        owner,
        admitted,
        &commands[5..],
        false,
        false,
        distribution_id,
    )
    .await?;
    assert_eq!(
        retry,
        [(CommandStatus::DuplicateReplay, replies[5].1.clone())]
    );

    // A cold ingress must recover the same durable result even if the new item view cannot
    // resolve the original handle. An unresolved handle on its own cannot authorize a move.
    let (kind, payload) = &commands[5];
    let original = admitted.item_fence.ok_or("Quick Loot fence")?;
    super::set_receipt_replay_generation(pool, original, original.connection_generation.get() + 1)
        .await?;
    let blocker = super::lock_character_root(pool).await?;
    let original_use = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: distribution_id,
        item_fence: admitted.item_fence,
    };
    let retry = || owner.quick_loot_destinations(*admitted, original_use, (*kind, payload), None);
    let durable_retry = retry().await;
    blocker.rollback().await?;
    super::set_receipt_replay_generation(pool, original, original.connection_generation.get())
        .await?;
    assert_eq!(durable_retry, Some(replies[5].clone()));

    let holder = crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?;
    let busy_reply = retry().await;
    drop(holder);
    assert_eq!(
        busy_reply,
        Some((
            CommandStatus::Rejected,
            oteryn_protocol_oteryn::quick_loot::encode_quick_loot_refusal(
                oteryn_protocol_oteryn::quick_loot::QuickLootRefusal::Busy,
            ),
        ))
    );

    Ok(())
}

async fn quick_loot_receipt_guard(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    pool: &sqlx::PgPool,
    assign: QuickLootRequest,
    legacy: bool,
) -> TestResult {
    let supported: &[u32] = if legacy {
        &[4, 6, 98, CAPABILITY_QUICK_LOOT_DESTINATIONS_V1]
    } else {
        &[4, 6, 98, CAPABILITY_QUICK_LOOT_TARGET_HANDLES]
    };
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), supported)
            .ok_or("quick loot capability selection")?;
    let (request, kind) = if legacy {
        let request = QuickLootRequest {
            action: QuickLootAction::AssignLoot,
            ..assign
        };
        (request, request.action.command_type())
    } else {
        let request = QuickLootRequest {
            recipient: Some(QuickLootRecipient::MainContainer),
            recipient_id: None,
            ..assign
        };
        (request, COMMAND_TYPE_QUICK_LOOT_V2)
    };
    let payload = encode_quick_loot_request(&request).map_err(debug)?;
    let original = admitted.item_fence.ok_or("original fence")?;
    let command_id = admitted.continuity.next_command_id;
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: Some(original),
    };
    let written = if legacy {
        owner
            .quick_loot_destinations(*admitted, command, (kind, &payload), Some(request))
            .await
    } else {
        owner
            .quick_loot_targets(*admitted, command, &payload, request, None)
            .await
    }
    .ok_or("writer reply")?;
    assert_eq!(written.0, CommandStatus::Accepted);
    let wire_command = if legacy {
        let mut tx = pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let changed = sqlx::query(
            "UPDATE game_quick_loot_receipts SET original_fence=NULL
             WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric",
        )
        .bind(admitted.game_session_id.as_bytes().as_slice())
        .bind(command_id.to_string())
        .execute(&mut *tx)
        .await?;
        assert_eq!(changed.rows_affected(), 1);
        tx.commit().await?;
        let mut successor = original;
        successor.connection_generation =
            crate::foundation::ConnectionGeneration::new(original.connection_generation.get() + 1)
                .map_err(debug)?;
        super::set_receipt_replay_generation(pool, original, successor.connection_generation.get())
            .await?;
        admitted.item_fence = Some(successor);
        admitted.continuity.connection_generation = successor.connection_generation.get();
        owner
            .states
            .spell_states
            .lock()
            .await
            .replace_cooldown_transport(
                admitted.runtime_actor.ok_or("successor actor")?,
                admitted.game_session_id,
                successor.connection_generation.get(),
            );
        (kind, payload)
    } else {
        // Even if the legacy type aliases command 114, the exact wire binding
        // records that these otherwise valid request bytes arrived on 6253.
        let mut tx = pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let changed = sqlx::query(
            "UPDATE game_quick_loot_receipts SET command_type=114
             WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric
               AND wire_command_type=6253 AND wire_request=$3",
        )
        .bind(admitted.game_session_id.as_bytes().as_slice())
        .bind(command_id.to_string())
        .bind(&payload)
        .execute(&mut *tx)
        .await?;
        assert_eq!(changed.rows_affected(), 1);
        tx.commit().await?;
        (COMMAND_TYPE_QUICK_LOOT, payload)
    };
    let (replies, _) =
        super::parameter_spell_fixtures::exchange(owner, admitted, &[wire_command], false, false)
            .await?;
    assert_eq!(replies, [(CommandStatus::Rejected, Vec::new())]);
    Ok(())
}

/// The Inbox shows a Store-delivered pouch by its fulfilment ID: a first assignment by that ID
/// resolves to the delivered item only for this character's own committed delivery.
async fn pouch_fulfilment_cases(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    pool: &sqlx::PgPool,
) -> TestResult {
    let uuid = |seed| sqlx::types::Uuid::from_bytes(id(seed));
    let pouch = uuid(71);
    let fulfilment = uuid(240);
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    // The row shape matches the Store Inbox projection, with a distinct item and fulfilment ID;
    // the account is first another one, so the delivery is not this character's.
    sqlx::query(
        "INSERT INTO store_delivery_receipts
           (operation_id, account_id, character_id, world_id, fulfilment_unit_id,
            result, recovery_generation, decided_at, item_instance_id, receipt)
         SELECT $1, $2, character_id, world_id, $3, 'COMMITTED', 1, 1, $4, decode('01','hex')
         FROM game_character_roots WHERE character_id=$5",
    )
    .bind(uuid(242))
    .bind(uuid(98))
    .bind(fulfilment.to_string())
    .bind(pouch)
    .bind(uuid(41))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let assign = |target: sqlx::types::Uuid| QuickLootRequest {
        recipient: Some(QuickLootRecipient::GoldPouch),
        recipient_id: Some(*target.as_bytes()),
        ..request(QuickLootAction::Assign)
    };
    assert_eq!(
        wire_requests(owner, admitted, &[(5, assign(fulfilment))]).await?[0].0,
        CommandStatus::Rejected
    );
    // Switch only the receipt's account before the first successful assignment.
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE store_delivery_receipts r SET account_id=c.account_id
         FROM game_character_roots c WHERE r.operation_id=$1 AND c.character_id=r.character_id",
    )
    .bind(uuid(242))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    assert_eq!(
        wire_requests(owner, admitted, &[(6, assign(fulfilment))]).await?[0].0,
        CommandStatus::Accepted
    );
    let saved: (sqlx::types::Uuid, bool) = sqlx::query_as(
        "SELECT unassigned_container_id, unassigned_gold_pouch
         FROM game_character_quick_loot_settings WHERE character_id=$1",
    )
    .bind(uuid(41))
    .fetch_one(pool)
    .await?;
    assert_eq!(saved, (pouch, true));
    // The exact item ID keeps its meaning.
    assert_eq!(
        wire_requests(owner, admitted, &[(7, assign(pouch))]).await?[0].0,
        CommandStatus::Accepted
    );
    println!("POSTGRES_CASE_EXECUTED gold_pouch_fulfilment_assignment");
    Ok(())
}

async fn wire_requests(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    requests: &[(u64, QuickLootRequest)],
) -> TestResult<Vec<(CommandStatus, QuickLootResult)>> {
    let mut input = Vec::new();
    for &(command_id, req) in requests {
        let payload = encode_quick_loot_request(&req).map_err(debug)?;
        let frame = oteryn_protocol_oteryn::encode_client_command(
            1,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id,
                command_type: COMMAND_TYPE_QUICK_LOOT,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        input.extend(u32::try_from(frame.len())?.to_be_bytes());
        input.extend(frame);
    }
    let output = serve_session(owner, admitted, &input).await?;
    let mut replies = Vec::new();
    let mut cursor = output.as_slice();
    while !cursor.is_empty() {
        let length = u32::from_be_bytes(cursor.get(..4).ok_or("length")?.try_into()?) as usize;
        let frame = cursor.get(4..4 + length).ok_or("frame")?;
        cursor = &cursor[4 + length..];
        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(frame).map_err(debug)?;
        if envelope.message_type() == oteryn_protocol_oteryn::MessageType::CommandResult {
            let reply =
                oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
            let result = if reply.status == CommandStatus::Rejected && !reply.payload.is_empty() {
                oteryn_protocol_oteryn::quick_loot::decode_quick_loot_refusal(reply.payload)
                    .map_err(debug)?;
                QuickLootResult {
                    items: Vec::new(),
                    committed_corpse_count: None,
                }
            } else {
                decode_quick_loot_result(reply.payload).map_err(debug)?
            };
            replies.push((reply.status, result));
        }
    }
    Ok(replies)
}

async fn equip_quiver_via_wire(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    pool: &sqlx::PgPool,
) -> TestResult {
    use oteryn_protocol_oteryn::item_view::*;
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (seed, key, count) in [
        (72, "oteryn:item.tibia.i35562", 1),
        (73, "oteryn:item.tibia.i3447", 1),
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            crate::durability::item_fee_burn::test_support::item(seed, key, "definition-r1", count),
        ))
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,2,encode($3,'hex')::uuid)").bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(72).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,encode($1,'hex')::uuid)").bind(id(73).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[4, 6, 12],
    )
    .ok_or("equip capabilities")?;
    assert!(admitted.continuity.selected_capabilities.contains(12));
    let command_id = admitted.continuity.next_command_id;
    let handle = admitted.continuity.item_view.handle_counter + 2;
    // Fresh handles above the retained counter: backpack first, newest entry (quiver) next.
    let payload = encode_item_move_intent_for(
        &ItemMoveIntent {
            source: std::num::NonZeroU64::new(handle).ok_or("quiver handle")?,
            destination: ItemMoveDestination::Equipment(EquipmentSlot::Ammo),
        },
        ItemMoveSelection {
            equip_drop: true,
            container_tree: false,
            world_interaction: false,
            manual_sort: false,
        },
    )
    .map_err(debug)?;
    let frame = oteryn_protocol_oteryn::encode_client_command(
        1,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id,
            command_type: 9,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    let mut input = u32::try_from(frame.len())?.to_be_bytes().to_vec();
    input.extend(frame);
    let output = serve_session(owner, &mut admitted, &input).await?;
    let mut cursor = output.as_slice();
    let mut moved = false;
    while !cursor.is_empty() {
        let length =
            u32::from_be_bytes(cursor.get(..4).ok_or("equip length")?.try_into()?) as usize;
        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(
            cursor.get(4..4 + length).ok_or("equip frame")?,
        )
        .map_err(debug)?;
        cursor = &cursor[4 + length..];
        if envelope.message_type() == oteryn_protocol_oteryn::MessageType::CommandResult {
            let reply =
                oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(
                reply.status,
                CommandStatus::Accepted,
                "equip command result"
            );
            assert_eq!(
                decode_item_move_result_for(
                    reply.payload,
                    ItemMoveSelection {
                        equip_drop: true,
                        container_tree: false,
                        world_interaction: false,
                        manual_sort: false,
                    }
                )
                .map_err(debug)?,
                ItemMoveOutcome::Moved
            );
            moved = true;
        }
    }
    assert!(moved, "populated quiver equips through serve_admitted");
    let slot:i16=sqlx::query_scalar("SELECT slot FROM game_character_equipment_slots WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(72).as_slice()).fetch_one(pool).await?;
    assert_eq!(slot, 10);

    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (seed, key, count, ordinal) in [
        (74, "oteryn:item.tibia.i3577", 1, 3_i64),
        (75, "oteryn:item.tibia.i3447", 100, 4_i64),
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(
            crate::durability::item_fee_burn::test_support::item(seed, key, "definition-r1", count),
        ))
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,encode($3,'hex')::uuid)").bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(ordinal).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[4, 6, 12, 14],
    )
    .ok_or("quiver insertion capabilities")?;
    let selection = ItemMoveSelection {
        equip_drop: true,
        container_tree: true,
        world_interaction: false,
        manual_sort: false,
    };
    // Fresh handles: main, newest ammo, meat, assigned bag, equipped quiver.
    let base = admitted.continuity.item_view.handle_counter;
    assert_eq!(
        wire_move(
            owner,
            &mut admitted,
            ItemMoveIntent {
                source: std::num::NonZeroU64::new(base + 3).ok_or("meat handle")?,
                destination: ItemMoveDestination::Container(
                    std::num::NonZeroU64::new(base + 5).ok_or("quiver handle")?,
                    None
                )
            },
            selection
        )
        .await?,
        ItemMoveOutcome::NotSupported
    );
    let base = admitted.continuity.item_view.handle_counter;
    assert_eq!(
        wire_move(
            owner,
            &mut admitted,
            ItemMoveIntent {
                source: std::num::NonZeroU64::new(base + 2).ok_or("ammo handle")?,
                destination: ItemMoveDestination::Container(
                    std::num::NonZeroU64::new(base + 5).ok_or("quiver handle")?,
                    None
                )
            },
            selection
        )
        .await?,
        ItemMoveOutcome::Moved
    );
    let quantity:i64=sqlx::query_scalar("SELECT sum(i.quantity)::bigint FROM game_item_nested_entries n JOIN game_item_instances i USING(item_instance_id) WHERE n.parent_item_instance_id=encode($1,'hex')::uuid").bind(id(72).as_slice()).fetch_one(pool).await?;
    assert_eq!(
        quantity, 101,
        "ammo-only insertion merges and conserves every arrow"
    );
    Ok(())
}

async fn fixture_overload_pouch(pool: &sqlx::PgPool, coin_weight: Option<u32>) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    if let Some(coin_weight) = coin_weight {
        let (level,vocation):(i64,Option<String>)=sqlx::query_as("SELECT p.level,b.vocation FROM game_character_progression_state p LEFT JOIN game_character_build_state b USING(character_id) WHERE p.character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&mut *tx).await?;
        let capacity = oteryn_gameplay_items::item_capacity::project_global_capacity_centi_oz(
            u32::try_from(level)?,
            vocation.as_deref().unwrap_or("none"),
        )
        .map_err(debug)?;
        let stack_weight = 100 * u64::from(coin_weight);
        let full_stacks = capacity
            .checked_div(stack_weight)
            .ok_or("zero coin weight")?;
        let rows = i64::try_from(full_stacks + 1)?;
        assert!(rows < 50_000, "bounded fixture capacity");
        sqlx::query("WITH minted AS (INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) SELECT game_character_uuid_v7(),encode($1,'hex')::uuid,'Item','oteryn:item.tibia.i3031','definition-r1',100,1,game_character_uuid_v7() FROM generate_series(1,$3::bigint) RETURNING item_instance_id) INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) SELECT item_instance_id,encode($1,'hex')::uuid,encode($2,'hex')::uuid,1000+row_number() OVER(),item_instance_id FROM minted").bind(id(42).as_slice()).bind(id(71).as_slice()).bind(rows).execute(&mut *tx).await?;
    } else {
        sqlx::query("WITH removed AS (DELETE FROM game_item_nested_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid AND placement_ordinal>1000 RETURNING item_instance_id) DELETE FROM game_item_instances WHERE item_instance_id IN(SELECT item_instance_id FROM removed)").bind(id(71).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

async fn serve_session(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    input: &[u8],
) -> TestResult<Vec<u8>> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    client.write_all(input).await?;
    client.shutdown().await?;
    let end = crate::gameplay_transport::connection::serve_admitted(
        &mut server,
        *admitted,
        owner,
        crate::gameplay_transport::connection::IDLE_LIVENESS,
    )
    .await;
    drop(server);
    let mut output = Vec::new();
    client.read_to_end(&mut output).await?;
    match end {
        crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(next) => {
            *admitted = next
        }
        other => return Err(format!("wire session ended: {other:?}").into()),
    }
    Ok(output)
}

async fn wire_move(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut crate::gameplay_transport::connection::AdmittedSession,
    intent: oteryn_protocol_oteryn::item_view::ItemMoveIntent,
    selection: oteryn_protocol_oteryn::item_view::ItemMoveSelection,
) -> TestResult<oteryn_protocol_oteryn::item_view::ItemMoveOutcome> {
    use oteryn_protocol_oteryn::item_view::*;
    let command_id = admitted.continuity.next_command_id;
    let payload = encode_item_move_intent_for(&intent, selection).map_err(debug)?;
    let frame = oteryn_protocol_oteryn::encode_client_command(
        1,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id,
            command_type: 9,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    let mut input = u32::try_from(frame.len())?.to_be_bytes().to_vec();
    input.extend(frame);
    let output = serve_session(owner, admitted, &input).await?;
    let mut cursor = output.as_slice();
    let mut result = None;
    while !cursor.is_empty() {
        let length = u32::from_be_bytes(cursor.get(..4).ok_or("move length")?.try_into()?) as usize;
        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(
            cursor.get(4..4 + length).ok_or("move frame")?,
        )
        .map_err(debug)?;
        cursor = &cursor[4 + length..];
        if envelope.message_type() == oteryn_protocol_oteryn::MessageType::CommandResult {
            let reply =
                oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(reply.status, CommandStatus::Accepted);
            assert!(result.is_none());
            result = Some(decode_item_move_result_for(reply.payload, selection).map_err(debug)?);
        }
    }
    result.ok_or_else(|| "command 9 did not return a result".into())
}

#[test]
fn quick_loot_lost_ack_recovers_on_real_resume() -> super::TestResult {
    std::thread::Builder::new()
        .name("quick-loot-lost-ack".into())
        .stack_size(64 << 20)
        .spawn(|| lost_ack_scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "quick-loot lost-ack scenario panicked")?
        .map_err(Into::into)
}
