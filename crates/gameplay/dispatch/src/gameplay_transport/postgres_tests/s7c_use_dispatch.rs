//! Plain USE through the negotiated connection, backed by the real item owners.
use super::fixture::{Harness, debug, id, join_two};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::item_look_fixtures::{read_frame, seed_main_backpack};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::native_gameplay::NativeGameplayState;
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::durability::consume_transform::CRYSTAL_PACKAGE;
use crate::durability::item_mint::{
    CORPSE_MATERIALIZATION_PURPOSE_KEY, GroundPlacement, ItemMintCause, ItemMintOutcome,
    ItemMintRequest, TypedDefinitionRef,
};
use crate::foundation::{
    ActivityTransferMember, AuthenticatedTransportRefV1, ChannelContentPin, CharacterId,
    CharacterLease, ExactActorRef, GameSessionId, MessageType, MovementLocalPosition, WorldId,
    decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome,
    FreshAdmissionAttempt, FreshAdmissionAuthority, GraceExpiryResult, IDLE_LIVENESS,
    ResumeAttempt, UseCommand, UseOutcome, serve_admitted,
};
use crate::gameplay_transport::item_view::{
    InventoryItems, ItemKey, ItemTargetObservation, SessionItemView,
};
use crate::gameplay_transport::world_map::{MapUpdate, MapViewError, SessionMapView};
use crate::gameplay_transport::{
    COMMAND_HOLDER_WINDOW, ComposedFreshAdmission, item_fence_of,
    world_spatial::{ChannelEntities, WorldSpatialObservation},
};
use oteryn_gameplay_items::drome_cube::DROME_CUBE_KEY;
use oteryn_protocol_oteryn::item_view::{
    ItemEntry, ItemHandle, STATE_DOMAIN_CHARACTER_INVENTORY, decode_character_inventory,
};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY;
use oteryn_protocol_oteryn::world_spatial_entities::{
    EntityDetail, decode_world_spatial_entities_snapshot_with_item_handles,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_snapshot_chunk,
    encode_client_command,
};
use std::num::NonZeroU32;
use std::time::{Duration, Instant};
use tokio::io::{AsyncWriteExt as _, DuplexStream};

const GOLD: &str = "oteryn:item.tibia.i3031";
const PLATINUM: &str = "oteryn:item.tibia.i3035";
const SCROLL: &str = "oteryn:item.tibia.i43946";
const MEAT: &str = "oteryn:item.tibia.i3577";
const POTION: &str = "oteryn:item.tibia.i266";
const RAT: &str = "oteryn:creature.rat";

#[derive(Clone, Copy)]
enum Case {
    Gold,
    CubeShort,
    SpellLaneBusy,
    CubeExhausted,
    AidProbeExhausted,
    OrdinaryUse,
    PlainConsumableBehindReceipt(&'static str),
    CubeCommitted,
    CoinCommitted,
    CoinDefinitiveRollback { converter: bool },
    CoinLookupReadAckLost,
    CoinFinalizationReadFailure,
    CrystalPackageRecovery,
    CoinGraceExpiry,
    CoinNotApplied,
    CoinAcceptanceAckLost,
    ScrollDefinitionCommitted,
    ScrollHandleCommitted,
    ScrollRuneCommitted,
    ScrollRolledBack,
    ScrollWithoutCapability,
}

impl Case {
    fn scroll_lost_ack(self) -> bool {
        matches!(
            self,
            Self::ScrollDefinitionCommitted
                | Self::ScrollHandleCommitted
                | Self::ScrollRuneCommitted
        )
    }

    fn scroll_handle(self) -> bool {
        matches!(
            self,
            Self::ScrollHandleCommitted | Self::ScrollRuneCommitted
        )
    }
}

#[test]
fn s7c_plain_gold_use_converts_and_replays_with_rune_capability() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::Gold)
}

#[test]
fn s7c_cube_use_survives_a_short_holder_checkout() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::CubeShort)
}

#[test]
fn s7c_fresh_carried_use_rejects_at_the_spell_lane_deadline() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::SpellLaneBusy)
}

#[test]
fn s7c_cube_use_rejects_and_logs_when_holder_stays_busy() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::CubeExhausted)
}

#[test]
fn s7c_kooldown_aid_probe_exhaustion_rejects_cube_use() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::AidProbeExhausted)
}

#[test]
fn s7c_i14_use_returns_typed_outcomes_on_one_connection() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::OrdinaryUse)
}

#[test]
fn i14_health_potion_use_bypasses_busy_unrelated_receipt_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::PlainConsumableBehindReceipt(POTION))
}

#[test]
fn i14_meat_use_bypasses_busy_unrelated_receipt_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::PlainConsumableBehindReceipt(MEAT))
}

#[test]
fn s7c_resume_replays_committed_cube_after_lost_ack() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::CubeCommitted)
}

#[test]
fn s7c_resume_replays_committed_coin_with_retired_handle() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::CoinCommitted)
}

#[test]
fn coin_lookup_finalization_recovers_after_commit_and_receipt_read_failure_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::CoinFinalizationReadFailure)
}

#[test]
fn coin_and_converter_sequence_definitive_rollback_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(
        admin.clone(),
        Case::CoinDefinitiveRollback { converter: false },
    )?;
    run(admin, Case::CoinDefinitiveRollback { converter: true })
}

#[test]
fn coin_lookup_sequences_a_read_only_commit_ack_loss_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::CoinLookupReadAckLost)
}

#[test]
fn s7c_grace_expiry_settles_an_accepted_coin_exchange_before_retirement() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::CoinGraceExpiry)
}

#[test]
fn s7c_resume_rejects_unapplied_coin_exchange_without_converting() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::CoinNotApplied)
}

#[test]
fn s7c_resume_finishes_accepted_plain_coin_exchange() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::CoinAcceptanceAckLost)
}

#[test]
fn crystal_package_sequences_rollback_then_recovers_after_commit_and_read_failure_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::CrystalPackageRecovery)
}

#[test]
fn wheel_promotion_scroll_definition_lost_ack_replays_committed() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::ScrollDefinitionCommitted)
}

#[test]
fn wheel_promotion_scroll_handle_lost_ack_replays_committed() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::ScrollHandleCommitted)
}

#[test]
fn wheel_promotion_scroll_rune_fallback_lost_ack_replays_committed() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::ScrollRuneCommitted)
}

#[test]
fn wheel_promotion_scroll_rollback_replays_rejected() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::ScrollRolledBack)
}

#[test]
fn wheel_promotion_scroll_requires_item_use_capability() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run(admin, Case::ScrollWithoutCapability)
}

fn run(admin: String, case: Case) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?;
            let mut result = Ok(());
            let lines = oteryn_error_codes::capture(|| {
                result = runtime.block_on(scenario(admin, case));
            });
            result.map_err(|error| error.to_string())?;
            for (stage, expected) in [
                (
                    "stage=drome_cube_receipt",
                    matches!(case, Case::CubeExhausted),
                ),
                (
                    "stage=kooldown_aid_receipt",
                    matches!(case, Case::AidProbeExhausted | Case::OrdinaryUse),
                ),
            ] {
                let exhausted = lines.iter().any(|line| {
                    line.contains("event=session_durability_failed")
                        && line.contains(stage)
                        && line.contains("kind=holder_busy")
                });
                assert_eq!(exhausted, expected, "{stage}");
            }
            Ok::<(), String>(())
        })?
        .join()
        .map_err(|_| "S7C PostgreSQL thread panicked")??;
    Ok(())
}

async fn scenario(admin: String, case: Case) -> TestResult {
    let (label, entries): (_, &[(&str, i64)]) = match case {
        Case::Gold => ("s7c_gold", &[(GOLD, 100), (GOLD, 99)]),
        Case::CubeShort => ("s7c_cube_short", &[(DROME_CUBE_KEY, 1)]),
        Case::SpellLaneBusy => ("s7c_use_lane_busy", &[(DROME_CUBE_KEY, 1)]),
        Case::CubeExhausted => ("s7c_cube_exhausted", &[(DROME_CUBE_KEY, 1)]),
        Case::AidProbeExhausted => ("s7c_aid_probe_exhausted", &[(DROME_CUBE_KEY, 1)]),
        Case::OrdinaryUse => ("s7c_i14_use", &[(MEAT, 1), (POTION, 1)]),
        Case::PlainConsumableBehindReceipt(key) => (
            "i14_plain_consumable",
            if key == MEAT {
                &[(MEAT, 2)]
            } else {
                &[(POTION, 2)]
            },
        ),
        Case::CubeCommitted => ("s7c_cube_committed", &[(DROME_CUBE_KEY, 1)]),
        Case::CoinCommitted => ("s7c_coin_committed", &[(GOLD, 100)]),
        Case::CoinDefinitiveRollback { converter: false } => ("s7c_coin_rollback", &[(GOLD, 100)]),
        Case::CoinDefinitiveRollback { converter: true } => (
            "s7c_converter_rollback",
            &[(GOLD, 100), ("oteryn:item.tibia.i23722", 1)],
        ),
        Case::CoinLookupReadAckLost => ("s7c_coin_lookup_rollback", &[(GOLD, 100)]),
        Case::CoinFinalizationReadFailure => ("coin_finalization_recovery", &[(GOLD, 100)]),
        Case::CoinGraceExpiry => ("s7c_coin_grace_expiry", &[(GOLD, 100)]),
        Case::CoinNotApplied => ("s7c_coin_not_applied", &[(GOLD, 100)]),
        Case::CoinAcceptanceAckLost => ("s7c_coin_acceptance_ack_lost", &[(GOLD, 100)]),
        Case::CrystalPackageRecovery => ("crystal_package_recovery", &[(CRYSTAL_PACKAGE, 1)]),
        Case::ScrollDefinitionCommitted => ("wheel_scroll_def_ack", &[(SCROLL, 1)]),
        Case::ScrollHandleCommitted => ("wheel_scroll_handle_ack", &[(SCROLL, 1)]),
        Case::ScrollRuneCommitted => ("wheel_scroll_rune_ack", &[(SCROLL, 1)]),
        Case::ScrollRolledBack => ("wheel_scroll_rollback", &[(SCROLL, 1)]),
        Case::ScrollWithoutCapability => ("wheel_scroll_cap", &[(SCROLL, 1)]),
    };
    let h = Harness::create_with_admission_seed(admin, label, true, false).await?;
    if matches!(
        case,
        Case::CoinFinalizationReadFailure
            | Case::CoinDefinitiveRollback { .. }
            | Case::CoinLookupReadAckLost
    ) {
        eprintln!("coin finalization recovery fixture database created");
    }
    if matches!(case, Case::CrystalPackageRecovery) {
        eprintln!("crystal package recovery fixture database created");
    }
    let result = exercise(&h, case, entries).await;
    let cleanup = h.cleanup().await;
    result?;
    cleanup?;
    eprintln!("POSTGRES_CASE_COMPLETED {label}");
    Ok(())
}

async fn exercise(h: &Harness, case: Case, entries: &[(&str, i64)]) -> TestResult {
    let recovery = if matches!(
        case,
        Case::Gold
            | Case::CubeShort
            | Case::SpellLaneBusy
            | Case::OrdinaryUse
            | Case::PlainConsumableBehindReceipt(_)
            | Case::ScrollWithoutCapability
    ) {
        prepare_current_session(h).await?;
        None
    } else {
        let recovery = RecoverySource::start(h).await?;
        prepare_owned_session(h).await?;
        Some(recovery)
    };
    if matches!(case, Case::CrystalPackageRecovery) {
        sqlx::raw_sql("CREATE FUNCTION reject_crystal_package() RETURNS trigger LANGUAGE plpgsql AS $$
            BEGIN RAISE EXCEPTION 'test crystal package rollback' USING ERRCODE='25P04'; END $$;
            CREATE CONSTRAINT TRIGGER reject_crystal_package AFTER INSERT ON game_item_consume_transform_records
                DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION reject_crystal_package()")
            .execute(&h.pool).await?;
    }
    if matches!(case, Case::CoinGraceExpiry) {
        // Allow the accepted request to persist, then roll back its finalization.
        sqlx::raw_sql(
            "CREATE FUNCTION s7c_coin_no_commit() RETURNS trigger LANGUAGE plpgsql AS $$
                BEGIN RAISE EXCEPTION 's7c coin finalization refused' USING ERRCODE='23514'; END $$;
             CREATE TRIGGER s7c_coin_no_commit BEFORE UPDATE ON game_coin_exchange_receipts
                FOR EACH ROW EXECUTE FUNCTION s7c_coin_no_commit()",
        )
        .execute(&h.pool)
        .await?;
    }
    if matches!(case, Case::CoinDefinitiveRollback { .. }) {
        super::event_craft_recovery_fixtures::install_definitive_rollback(
            h, "game_coin_exchange_receipts", "UPDATE",
        ).await?;
    }
    seed_main_backpack(h, entries).await?;
    if case.scroll_lost_ack()
        || matches!(case, Case::ScrollRolledBack | Case::ScrollWithoutCapability)
    {
        super::atelier_fixtures::fixture::eligible(&h.pool).await?;
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native content")?;
    let index = native.item_index().ok_or("item index")?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice())
        .bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    let room = pin.qualified_room().clone();
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        room.map_revision_digest(),
        (2, 0, 7),
    );
    let deps = Dependencies::with_content(channel_pin, room, native.spell_book().clone())?;
    let definition = |key: &str| {
        index
            .revision(key)
            .and_then(|revision| index.definition_ref("Item", key, revision))
            .ok_or("item definition")
    };
    let bag = "oteryn:item.tibia.i2854";
    let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
        (bag, definition(bag)?.get() - 1),
        (GOLD, definition(GOLD)?.get() - 1),
    );
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let map = crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: crate::map::overlay::TilePos {
                x: 2,
                y: 0,
                floor: -7,
            },
        },
        world,
        deps.admitted.channel_id,
        |key| {
            let policy = native.item_policy(key, "definition-r1")?.record();
            let crate::content::ReferenceItemField::Known(physical) = &policy.semantics.physical
            else {
                return None;
            };
            Some(crate::map::facts::ItemDefinition {
                reference: definition(key).ok()?,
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
    let mut owner = deps.owner(h, &authority);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    if matches!(
        case,
        Case::CoinFinalizationReadFailure
            | Case::CoinDefinitiveRollback { .. }
            | Case::CoinGraceExpiry
            | Case::CoinLookupReadAckLost
            | Case::CrystalPackageRecovery
            | Case::CoinNotApplied
            | Case::CoinAcceptanceAckLost
    ) {
        super::initialize_positioned_actor_with_lease(&owner, &deps).await?;
    } else {
        deps.initialize(&owner).await;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
    }
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let (current, _) =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?;
    let fence = item_fence_of(current).ok_or("current item fence")?;
    if case.scroll_lost_ack()
        || matches!(
            case,
            Case::ScrollRolledBack | Case::OrdinaryUse | Case::PlainConsumableBehindReceipt(_)
        )
    {
        let lease = CharacterLease::new(
            CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
            fence.character_lease_generation,
        )
        .map_err(debug)?;
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(deps.actor, admitted.game_session_id, lease)
            .map_err(debug)?;
    }
    let corpse = if matches!(case, Case::OrdinaryUse) {
        Some(seed_rat_corpse(&owner, deps.actor, native).await?)
    } else {
        None
    };
    admitted.item_fence = Some(fence);
    if matches!(case, Case::CoinFinalizationReadFailure) {
        use crate::durability::item_loop_move::ItemLoopContent;
        use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
        let digest = NativeItemWeights(native).for_admission(&owner).loop_content_digest();
        // Start from an accepted plain gold conversion with no final result.
        sqlx::query("INSERT INTO game_coin_exchange_receipts(transaction_id,game_session_id,command_id,character_id,world_id,content_digest,exchange,amount,npc_identity,npc_generation,npc_key,catalogue_revision,conversation_revision,item_source)
            SELECT game_character_uuid_v7(),encode($1,'hex')::uuid,1,encode($2,'hex')::uuid,world_id,$3,1,1,decode(replace(item_instance_id::text,'-',''),'hex'),1,'item-use',1,1,item_instance_id
            FROM game_item_instances WHERE definition_production_key=$4 AND lifecycle=1")
            .bind(admitted.game_session_id.as_bytes().as_slice())
            .bind(fence.character_id.as_bytes().as_slice())
            .bind(digest.as_slice())
            .bind(GOLD)
            .execute(&h.pool).await?;
        assert_eq!(count(h, "SELECT count(*) FROM game_coin_exchange_receipts WHERE result=0").await?, 1);
    }
    let supported: &[u32] = match case {
        // Scrolls use ITEM_USE_V1. WORLD_INTERACTION_V1 also requires it.
        Case::ScrollWithoutCapability => &[4, 6, 18],
        Case::ScrollHandleCommitted => &[4, 6, 11, 15, 18, 171],
        _ => &[4, 6, 11, 15, 18, 22, 171],
    };
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), supported)
            .ok_or("selected USE capabilities")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        supported
    );
    owner.states.command_ingress.admit(admitted.game_session_id);
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let wire_owner = WireOwner {
        owner: &owner,
        case,
    };
    let serving = async {
        let end = serve_admitted(&mut server, admitted, &wire_owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let client_task = async {
        let (inventory, corpse_handle) = read_inventory(&mut client, corpse).await?;
        match case {
            Case::OrdinaryUse => {
                let handle = |key| -> TestResult<_> {
                    let item_definition = definition(key)?;
                    Ok(inventory
                        .iter()
                        .find(|item| item.item_definition_ref == item_definition)
                        .ok_or("carried consumable")?
                        .handle)
                };
                let meat = handle(MEAT)?;
                let potion = handle(POTION)?;
                let corpse = corpse_handle.ok_or("fresh Rat corpse handle")?;
                for (command, item, expected) in [
                    (1, meat, (CommandStatus::Rejected, UseDisposition::Rejected)),
                    (2, meat, (CommandStatus::Accepted, UseDisposition::Committed)),
                    (3, potion, (CommandStatus::Accepted, UseDisposition::Committed)),
                    (4, corpse, (CommandStatus::Accepted, UseDisposition::Committed)),
                    (4, corpse, (CommandStatus::DuplicateReplay, UseDisposition::Committed)),
                ] {
                    send_use(&mut client, 1, command, UseTarget::Item(item)).await?;
                    assert_eq!(read_use(&mut client, command).await?, expected);
                }
                client.shutdown().await?;
                Ok(None)
            }
            Case::PlainConsumableBehindReceipt(key) => {
                let source = definition(key)?;
                let item = inventory
                    .iter()
                    .find(|item| item.item_definition_ref == source)
                    .ok_or("carried consumable")?;
                send_use(&mut client, 1, 1, UseTarget::Item(item.handle)).await?;
                assert_eq!(
                    read_use(&mut client, 1).await?,
                    (CommandStatus::Accepted, UseDisposition::Committed)
                );
                client.shutdown().await?;
                Ok(None)
            }
            Case::Gold => {
                assert_gold_wire(&mut client, &inventory, definition(GOLD)?).await?;
                Ok::<_, Box<dyn std::error::Error>>(None)
            }
            Case::CoinDefinitiveRollback { converter } => {
                let handle = |key| -> TestResult<ItemHandle> {
                    let reference = definition(key)?;
                    inventory.iter().find(|item| item.item_definition_ref == reference)
                        .map(|item| item.handle).ok_or_else(|| "missing carried operand".into())
                };
                let gold = handle(GOLD)?;
                if converter {
                    let payload = encode_item_use_intent(&UseIntent {
                        target: UseTarget::Item(handle("oteryn:item.tibia.i23722")?),
                        use_with: None,
                        use_with_map_item: Some(
                            oteryn_protocol_oteryn::world_object::MapUseTarget::Item(gold),
                        ),
                        use_with_position: None,
                    })
                    .map_err(debug)?;
                    let frame = encode_client_command(
                        1,
                        &ClientCommandValue {
                            command_id: 1,
                            command_type: COMMAND_TYPE_USE_INTENT,
                            payload: &payload,
                        },
                    )?;
                    client.write_u32(u32::try_from(frame.len())?).await?;
                    client.write_all(&frame).await?;
                } else {
                    send_use(&mut client, 1, 1, UseTarget::Item(gold)).await?;
                }
                assert_no_use_result(&mut client).await?;
                Ok(None)
            }
            Case::CoinLookupReadAckLost => {
                let gold = definition(GOLD)?;
                let item = inventory.iter().find(|item| item.item_definition_ref == gold).ok_or("carried gold")?;
                send_use(&mut client, 1, 1, UseTarget::Item(item.handle)).await?;
                assert_eq!(read_use(&mut client, 1).await?.1, UseDisposition::Rejected);
                client.shutdown().await?;
                Ok(None)
            }
            Case::CubeShort => {
                send_use(
                    &mut client,
                    1,
                    1,
                    UseTarget::ItemByDefinition(definition(DROME_CUBE_KEY)?),
                )
                .await?;
                assert_eq!(
                    read_use(&mut client, 1).await?,
                    (CommandStatus::Accepted, UseDisposition::Committed)
                );
                client.shutdown().await?;
                Ok(None)
            }
            Case::SpellLaneBusy => {
                let cube = definition(DROME_CUBE_KEY)?;
                let target = UseTarget::Item(
                    inventory
                        .iter()
                        .find(|item| item.item_definition_ref == cube)
                        .ok_or("carried Cube")?
                        .handle,
                );
                let permit = owner.spell_lane.acquire().await.map_err(|_| "held lane")?;
                send_use(&mut client, 1, 1, target.clone()).await?;
                tokio::time::pause();
                let result = read_use(&mut client, 1).await;
                tokio::time::resume();
                assert_eq!(result?, (CommandStatus::Rejected, UseDisposition::Rejected));
                drop(permit);
                send_use(&mut client, 1, 2, target).await?;
                assert_eq!(
                    read_use(&mut client, 2).await?,
                    (CommandStatus::Accepted, UseDisposition::Committed),
                );
                client.shutdown().await?;
                Ok(None)
            }
            Case::CubeExhausted | Case::AidProbeExhausted => {
                let target = UseTarget::ItemByDefinition(definition(DROME_CUBE_KEY)?);
                for status in [CommandStatus::Rejected, CommandStatus::DuplicateReplay] {
                    send_use(&mut client, 1, 1, target.clone()).await?;
                    assert_eq!(read_use(&mut client, 1).await?, (status, UseDisposition::Rejected));
                }
                client.shutdown().await?;
                Ok(None)
            }
            Case::CrystalPackageRecovery => {
                let target = UseTarget::ItemByDefinition(definition(CRYSTAL_PACKAGE)?);
                send_use(&mut client, 1, 1, target.clone()).await?;
                assert_eq!(read_use(&mut client, 1).await?, (CommandStatus::Rejected, UseDisposition::Rejected));
                assert_eq!(count(h, "SELECT count(*) FROM game_item_consume_transform_records").await?, 0);
                sqlx::query("DROP TRIGGER reject_crystal_package ON game_item_consume_transform_records").execute(&h.pool).await?;
                super::maintain_ready(owner.root).await?;
                send_use(&mut client, 1, 2, target.clone()).await?;
                assert_no_use_result(&mut client).await?;
                Ok(Some(target))
            }
            Case::ScrollWithoutCapability => {
                let scroll = definition(SCROLL)?;
                let handle = inventory
                    .iter()
                    .find(|item| item.item_definition_ref == scroll)
                    .ok_or("scroll in initial view")?
                    .handle;
                for (command, target) in [
                    (1, UseTarget::Item(handle)),
                    (2, UseTarget::ItemByDefinition(scroll)),
                ] {
                    send_use(&mut client, 1, command, target).await?;
                    assert_ne!(
                        read_use(&mut client, command).await?.1,
                        UseDisposition::Committed
                    );
                }
                client.shutdown().await?;
                Ok(None)
            }
            _ => {
                let target = if case.scroll_handle() {
                    let scroll = definition(SCROLL)?;
                    let item = inventory
                        .iter()
                        .find(|item| item.item_definition_ref == scroll)
                        .ok_or("scroll in initial view")?;
                    UseTarget::Item(item.handle)
                } else if matches!(
                    case,
                    Case::ScrollDefinitionCommitted | Case::ScrollRolledBack
                ) {
                    UseTarget::ItemByDefinition(definition(SCROLL)?)
                } else if matches!(
                    case,
                    Case::CoinCommitted
                        | Case::CoinNotApplied
                        | Case::CoinGraceExpiry
                        | Case::CoinFinalizationReadFailure
                        | Case::CoinAcceptanceAckLost
                ) {
                    let gold = definition(GOLD)?;
                    let stack = inventory
                        .iter()
                        .find(|item| item.item_definition_ref == gold && item.count.get() == 100)
                        .ok_or("full stack in initial view")?;
                    UseTarget::Item(stack.handle)
                } else {
                    UseTarget::ItemByDefinition(definition(DROME_CUBE_KEY)?)
                };
                send_use(&mut client, 1, 1, target.clone()).await?;
                assert_no_use_result(&mut client).await?;
                Ok(Some(target))
            }
        }
    };
    let (end, client_result) =
        tokio::time::timeout(Duration::from_secs(20), join_two(serving, client_task)).await?;
    let original_target = client_result?;
    let ConnectionEnd::AdmittedThenDisconnected(retained) = end else {
        return Err(format!("unexpected connection end: {end:?}").into());
    };
    match case {
        Case::OrdinaryUse => {
            assert_eq!(retained.continuity.next_command_id, 5);
            let bag = h
                .root
                .read_character_backpack(&authority, fence.character_id)
                .await?
                .ok_or("durable backpack")?;
            assert!(
                bag.entries.iter().all(|entry| {
                    !matches!(entry.item.definition.production_key.as_str(), MEAT | POTION)
                }),
                "meat and potion were consumed"
            );
        }
        Case::PlainConsumableBehindReceipt(key) => {
            assert_eq!(retained.continuity.next_command_id, 2);
            let bag = h
                .root
                .read_character_backpack(&authority, fence.character_id)
                .await?
                .ok_or("durable backpack")?;
            let quantity = |key: &str| {
                bag.entries
                    .iter()
                    .filter(|entry| entry.item.definition.production_key == key)
                    .map(|entry| entry.item.quantity)
                    .sum::<u32>()
            };
            assert_eq!(quantity(key), 1, "one {key} was consumed");
            if key == POTION {
                assert_eq!(quantity("oteryn:item.tibia.i285"), 1, "empty flask");
            }
            eprintln!("I14_PLAIN_CONSUMABLE_BEHIND_RECEIPT_CHECKED {key}");
        }
        Case::Gold => {
            assert_eq!(retained.continuity.next_command_id, 3);
            assert_eq!(
                count(h, "SELECT count(*) FROM game_coin_exchange_receipts").await?,
                2
            );
            let bag = h
                .root
                .read_character_backpack(&authority, fence.character_id)
                .await?
                .ok_or("durable backpack")?;
            let quantity = |key| {
                bag.entries
                    .iter()
                    .filter(|entry| entry.item.definition.production_key == key)
                    .map(|entry| entry.item.quantity)
                    .sum::<u32>()
            };
            assert_eq!(quantity(GOLD), 99);
            assert_eq!(quantity(PLATINUM), 1);
        }
        Case::CubeShort => {
            assert_eq!(retained.continuity.next_command_id, 2);
            assert_eq!(
                count(h, "SELECT count(*) FROM game_drome_cube_uses").await?,
                1
            );
        }
        Case::SpellLaneBusy => {
            assert_eq!(retained.continuity.next_command_id, 3);
            assert_eq!(
                count(h, "SELECT count(*) FROM game_drome_cube_uses").await?,
                1
            );
        }
        Case::CubeExhausted | Case::AidProbeExhausted => {
            assert_eq!(retained.continuity.next_command_id, 2);
            assert_eq!(
                count(h, "SELECT count(*) FROM game_drome_cube_uses").await?,
                0
            );
        }
        Case::CubeCommitted => assert_eq!(
            count(h, "SELECT count(*) FROM game_drome_cube_uses").await?,
            1
        ),
        Case::CoinCommitted | Case::CoinFinalizationReadFailure => assert_eq!(
            count(
                h,
                "SELECT count(*) FROM game_coin_exchange_receipts WHERE result=1"
            )
            .await?,
            1
        ),
        Case::CrystalPackageRecovery => assert_eq!(
            count(h, "SELECT count(*) FROM game_item_consume_transform_records").await?, 1,
        ),
        Case::CoinNotApplied => assert_eq!(
            count(h, "SELECT count(*) FROM game_coin_exchange_receipts").await?,
            0
        ),
        Case::CoinAcceptanceAckLost => assert_eq!(
            count(
                h,
                "SELECT count(*) FROM game_coin_exchange_receipts WHERE result=0 AND item_source IS NOT NULL AND converter_source IS NULL AND converter_kind IS NULL"
            )
            .await?,
            1
        ),
        Case::CoinDefinitiveRollback { .. } | Case::CoinGraceExpiry => {
            assert_eq!(retained.continuity.next_command_id, 2);
            let ingress = &owner.states.command_ingress;
            let (original, _, receipt) = ingress
                .pending_use_receipt(retained.game_session_id, retained.item_fence)
                .flatten()
                .ok_or("original coin recovery binding")?;
            assert!(matches!(
                receipt,
                crate::gameplay_transport::session_ingress::UseReceipt::Coin
            ));
            assert_eq!(original.command_id().get(), 1);
            assert!(ingress.pending_reconciliation(original));
            let results = || {
                sqlx::query_scalar::<_, i16>("SELECT result FROM game_coin_exchange_receipts")
                    .fetch_all(&h.pool)
            };
            let coins = || {
                sqlx::query_as::<_, (i64, i64)>(
                    "SELECT COALESCE(sum(quantity) FILTER (WHERE definition_production_key=$1), 0)::bigint,
                            COALESCE(sum(quantity) FILTER (WHERE definition_production_key=$2), 0)::bigint
                     FROM game_item_instances WHERE lifecycle=1",
                )
                .bind(GOLD)
                .bind(PLATINUM)
                .fetch_one(&h.pool)
            };
            assert_eq!(results().await?, [0]);
            assert_eq!(coins().await?, (100, 0));
            super::maintain_ready(owner.root).await?;
            if matches!(case, Case::CoinGraceExpiry) {
                super::seed_control_loss(
                    &h.pool,
                    &owner.runtime,
                    deps.actor,
                    retained.game_session_id,
                    -1,
                )
                .await?;
                assert!(
                    !owner
                        .settle_pending_world_use_before_release(&retained)
                        .await
                );
                assert!(ingress.pending_reconciliation(original));
                sqlx::query("DROP TRIGGER s7c_coin_no_commit ON game_coin_exchange_receipts")
                    .execute(&h.pool)
                    .await?;
                assert_eq!(
                    tokio::time::timeout(
                        Duration::from_secs(20),
                        owner.expire_control_loss(retained)
                    )
                    .await?,
                    GraceExpiryResult::Released,
                );
                assert!(matches!(
                    ingress.pending_use_receipt(retained.game_session_id, retained.item_fence),
                    Some(None)
                ));
            } else {
                assert_eq!(
                    owner.lose_control(retained, Duration::ZERO, None).await,
                    ControlLossResult::Recorded,
                );
                sqlx::query("DROP TRIGGER reject_event_commit ON game_coin_exchange_receipts")
                    .execute(&h.pool)
                    .await?;
                let (_, replay) =
                    super::item_mutation_receipt::recover(&owner, retained, original).await?;
                assert_eq!(
                    decode_use_result(&replay).map_err(debug)?,
                    UseDisposition::Committed
                );
            }
            assert!(!ingress.pending_reconciliation(original));
            assert_eq!(results().await?, [1]);
            assert_eq!(coins().await?, (0, 1));
            if matches!(case, Case::CoinDefinitiveRollback { converter: true }) {
                let charges: i32 = sqlx::query_scalar(
                    "SELECT t.charges FROM game_item_timed_states t JOIN game_item_instances i USING(item_instance_id)
                     WHERE i.definition_production_key='oteryn:item.tibia.i23722' AND i.lifecycle=1"
                ).fetch_one(&h.pool).await?;
                assert_eq!(charges, 499);
            }
            return Ok(());
        }
        Case::CoinLookupReadAckLost => {
            assert_eq!(retained.continuity.next_command_id, 2);
            assert!(owner.states.command_ingress.resumable(&retained));
            assert_eq!(count(h, "SELECT count(*) FROM game_coin_exchange_receipts").await?, 0);
        }
        Case::ScrollDefinitionCommitted
        | Case::ScrollHandleCommitted
        | Case::ScrollRuneCommitted
        | Case::ScrollRolledBack
        | Case::ScrollWithoutCapability => {
            let expected = i64::from(case.scroll_lost_ack());
            assert_eq!(
                count(
                    h,
                    "SELECT count(*) FROM game_item_use_records WHERE cause_kind=3358"
                )
                .await?,
                expected
            );
            let live = count(h, "SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i43946' AND lifecycle=1").await?;
            assert_eq!(live, 1 - expected);
        }
    }
    if let Some(target) = original_target {
        if matches!(
            case,
            Case::CoinFinalizationReadFailure
                | Case::CrystalPackageRecovery
                | Case::CoinNotApplied
                | Case::CoinAcceptanceAckLost
        ) {
            super::maintain_ready(owner.root).await?;
        }
        assert!(!owner.states.command_ingress.resumable(&retained));
        assert_eq!(
            owner.lose_control(retained, Duration::ZERO, None).await,
            ControlLossResult::Recorded
        );
        if matches!(case, Case::CoinFinalizationReadFailure) {
            let ingress = &owner.states.command_ingress;
            let (original, _, _) = ingress.pending_use_receipt(retained.game_session_id, retained.item_fence)
                .flatten().ok_or("coin finalization binding survived")?;
            sqlx::query("ALTER TABLE game_coin_exchange_receipts RENAME TO unreadable_coin_exchange_receipts")
                .execute(&h.pool).await?;
            let unavailable = owner.recover_pending_use_receipt(&retained).await;
            sqlx::query("ALTER TABLE unreadable_coin_exchange_receipts RENAME TO game_coin_exchange_receipts")
                .execute(&h.pool).await?;
            assert_eq!(unavailable, None);
            assert!(ingress.pending_reconciliation(original));
        }
        if matches!(case, Case::CrystalPackageRecovery) {
            let ingress = &owner.states.command_ingress;
            let (original, payload, _) = ingress.pending_use_receipt(retained.game_session_id, retained.item_fence)
                .flatten().ok_or("crystal package USE binding survived")?;
            assert_eq!(original.command_id().get(), 2);
            sqlx::query("ALTER TABLE game_item_consume_transform_records RENAME TO unreadable_crystal_package")
                .execute(&h.pool).await?;
            let unavailable = owner.recover_pending_use_receipt(&retained).await;
            sqlx::query("ALTER TABLE unreadable_crystal_package RENAME TO game_item_consume_transform_records")
                .execute(&h.pool).await?;
            assert_eq!(unavailable, None);
            assert!(ingress.pending_reconciliation(original));
            let (_, reply) = super::item_mutation_receipt::resume_replay_command(
                &owner, retained, original, COMMAND_TYPE_USE_INTENT, &payload, retained.continuity.server_sequence,
            ).await?;
            assert_eq!(decode_use_result(&reply).map_err(debug)?, UseDisposition::Committed);
            assert!(!ingress.pending_reconciliation(original));
            return Ok(());
        }
        let token = RecoverySource::token(2)?;
        let resumed = owner
            .resume(ResumeAttempt {
                game_session_id: retained.game_session_id,
                recovery_material: token.as_bytes(),
                transport: AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?,
                last_applied_server_sequence: retained.continuity.server_sequence,
                supported_capabilities: supported,
            })
            .await
            .map_err(|error| format!("pending USE resume: {error:?}"))?;
        assert!(owner.states.command_ingress.resumable(&resumed));
        assert_eq!(resumed.continuity.next_command_id, 2);
        if matches!(case, Case::CoinAcceptanceAckLost) {
            assert_eq!(
                sqlx::query_scalar::<_, i16>("SELECT result FROM game_coin_exchange_receipts")
                    .fetch_all(&h.pool)
                    .await?,
                vec![1],
                "resume finalized the accepted exchange before replay"
            );
        }
        if case.scroll_lost_ack() || matches!(case, Case::ScrollRolledBack) {
            assert_scroll_handoff_prepares(&owner, resumed).await?;
        }

        let committed = case.scroll_lost_ack()
            || matches!(
                case,
                Case::CubeCommitted
                    | Case::CoinCommitted
                    | Case::CoinFinalizationReadFailure
                    | Case::CoinAcceptanceAckLost
            );
        let expected = if committed {
            UseDisposition::Committed
        } else {
            UseDisposition::Rejected
        };
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async {
            let end = serve_admitted(&mut server, resumed, &wire_owner, IDLE_LIVENESS).await;
            drop(server);
            end
        };
        let replay = async {
            let (inventory, _) = read_inventory(&mut client, None).await?;
            if let UseTarget::Item(old) = target {
                assert!(inventory.iter().all(|item| item.handle > old));
                let (key, quantity) = if case.scroll_handle() {
                    (SCROLL, 1)
                } else {
                    (GOLD, 100)
                };
                let item_definition = definition(key)?;
                assert_eq!(
                    inventory
                        .iter()
                        .filter(|item| item.item_definition_ref == item_definition)
                        .map(|item| item.count.get())
                        .sum::<u32>(),
                    if committed { 0 } else { quantity },
                );
                if matches!(case, Case::CoinNotApplied | Case::CoinAcceptanceAckLost) {
                    let platinum = definition(PLATINUM)?;
                    assert_eq!(
                        inventory
                            .iter()
                            .filter(|item| item.item_definition_ref == platinum)
                            .map(|item| item.count.get())
                            .sum::<u32>(),
                        u32::from(committed)
                    );
                }
            } else {
                let item = definition(
                    if matches!(
                        case,
                        Case::ScrollDefinitionCommitted | Case::ScrollRolledBack
                    ) {
                        SCROLL
                    } else {
                        DROME_CUBE_KEY
                    },
                )?;
                assert_eq!(
                    inventory
                        .iter()
                        .filter(|entry| entry.item_definition_ref == item)
                        .map(|item| item.count.get())
                        .sum::<u32>(),
                    if committed { 0 } else { 1 },
                );
            }
            send_use(&mut client, 2, 1, target).await?;
            assert_eq!(
                read_use(&mut client, 1).await?,
                (CommandStatus::DuplicateReplay, expected)
            );
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (end, replay) =
            tokio::time::timeout(Duration::from_secs(20), join_two(serving, replay)).await?;
        replay?;
        assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
    }
    Ok(())
}

async fn assert_scroll_handoff_prepares(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    resumed: AdmittedSession,
) -> TestResult {
    let actor = resumed.runtime_actor.ok_or("resumed scroll user")?;
    let session = resumed.game_session_id;
    let destination = GameSessionId::decode(&id(99)).map_err(debug)?;
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let attack = owner.states.attack.lock().await;
    // These are the production admission steps used by House and boss entry.
    assert!(
        states
            .prepare_house_transfer_views(&runtime, &attack, actor, session, destination)
            .is_some(),
        "a resolved scroll must allow House transfer preparation"
    );
    let lease = runtime
        .bound_attacker_lease(actor, session)
        .map_err(debug)?;
    let member = ActivityTransferMember {
        source_actor: actor,
        source_session: session,
        source_lease: lease,
        destination_session: destination,
        destination_lease: CharacterLease::new(lease.character_id(), lease.generation() + 1)
            .map_err(debug)?,
        destination_cell: runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
    };
    let mut destination_states =
        crate::gameplay_transport::actor_spell::ChannelSpellStates::default();
    let mut prepared = states
        .prepare_activity_states(&mut destination_states, &[member])
        .map_err(|()| "a resolved scroll must allow native boss entry preparation")?;
    states.abort_activity_states(&mut prepared);
    Ok(())
}

async fn count(h: &Harness, query: &'static str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(query).fetch_one(&h.pool).await?)
}

struct WireOwner<'a, 'b, 'f, 's> {
    owner: &'a ComposedFreshAdmission<'b, 'f, 's>,
    case: Case,
}

impl FreshAdmissionAuthority for WireOwner<'_, '_, '_, '_> {
    fn session_commands(
        &self,
    ) -> Option<&crate::gameplay_transport::session_ingress::SessionCommands> {
        self.owner.session_commands()
    }

    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Unavailable)
    }

    async fn observe(&self, actor: ExactActorRef) -> Option<WorldSpatialObservation> {
        self.owner.observe(actor).await
    }

    async fn observe_visible_entities(&self, actor: ExactActorRef) -> Option<ChannelEntities> {
        // Every case negotiates world-spatial entities for the join snapshot.
        self.owner.observe_visible_entities(actor).await
    }

    async fn observe_character_inventory(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<InventoryItems> {
        self.owner.observe_character_inventory(actor, session).await
    }

    async fn observe_item_target(
        &self,
        actor: ExactActorRef,
        target: ItemKey,
    ) -> Option<ItemTargetObservation> {
        if !matches!(self.case, Case::OrdinaryUse) {
            return None;
        }
        let mut holder = crate::gameplay_transport::fixture_checkout(self.owner.root.checkout_ready())
            .expect("hold the fixture checkout before observing the item");
        let mut observe = std::pin::pin!(self.owner.observe_item_target(actor, target));
        let (first, refused) = crate::durability::observe_checkout_refusal(async {
            tokio::select! {
                biased;
                result = &mut observe => Some(result),
                () = std::future::ready(()) => None,
            }
        }).await;
        assert!(refused.is_some(), "first Rat corpse read must meet a busy holder");
        assert!(first.is_none(), "corpse open resolved before the holder returned");
        holder
            .return_to_pool_observed_until(Instant::now() + crate::durability::DB_PASS_DEADLINE)
            .await;
        observe.await
    }

    async fn observe_world_map(
        &self,
        actor: ExactActorRef,
        view: &mut SessionMapView,
        items: &mut SessionItemView,
    ) -> Option<Result<Option<MapUpdate>, MapViewError>> {
        self.owner.observe_world_map(actor, view, items).await
    }

    async fn item_use_pending(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.owner.item_use_pending(actor, session).await
    }

    async fn use_coin_converter(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: ItemKey,
        target: ItemKey,
    ) -> Result<Option<UseOutcome>, ()> {
        self.owner.use_coin_converter(actor, command, source, target).await
    }

    async fn use_item_by_definition(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        definition: NonZeroU32,
    ) -> UseOutcome {
        if matches!(self.case, Case::ScrollDefinitionCommitted) {
            crate::gameplay_transport::item_use::lose_next_promotion_scroll_ack();
        }
        if matches!(self.case, Case::ScrollRolledBack) {
            // Lose the transport at COMMIT after the real writer stages its changes.
            crate::gameplay_transport::item_use::interrupt_next_promotion_scroll_commit();
        }
        let write = self.owner.use_item_by_definition(actor, command, definition);
        if matches!(self.case, Case::CrystalPackageRecovery) && command.command_id == 2 {
            return crate::gameplay_transport::command_write::with_lost_use_ack(write).await;
        }
        write.await
    }

    async fn use_backpack_consumable(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
        definition: NonZeroU32,
        handle: ItemHandle,
    ) -> Option<UseOutcome> {
        self.owner
            .use_backpack_consumable(actor, command, item, definition, handle)
            .await
    }

    /// An unrelated event, quest or cosmetic receipt that could not be read
    /// issued nothing. The plain consumable must not wait for it.
    async fn use_event_item_with_binding(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _intent: UseIntent,
        _source: Option<ItemKey>,
        _legacy_binding: Option<[u8; 16]>,
        _visible_target: bool,
    ) -> Result<Option<UseOutcome>, crate::gameplay_transport::WriteState> {
        if matches!(self.case, Case::PlainConsumableBehindReceipt(_)) {
            return Err(crate::gameplay_transport::WriteState::ReceiptReadFailed(
                crate::gameplay_transport::ReceiptReadFailure::Unavailable,
            ));
        }
        Ok(None)
    }

    async fn use_item_completion(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> Option<UseOutcome> {
        if self.case.scroll_handle() {
            crate::gameplay_transport::item_use::lose_next_promotion_scroll_ack();
        }
        if matches!(self.case, Case::CoinNotApplied) {
            let (result, interrupted) =
                crate::durability::coin_exchange::with_interrupted_coin_acceptance(
                    self.owner.use_item_completion(actor, command, item),
                )
                .await;
            assert!(interrupted, "coin acceptance reached COMMIT before rollback");
            return result;
        }
        if matches!(self.case, Case::CoinAcceptanceAckLost) {
            let (result, held) = crate::durability::coin_exchange::with_stalled_coin_acceptance(
                self.owner.use_item_completion(actor, command, item),
            )
            .await;
            assert!(
                held,
                "coin acceptance committed before its response was withheld"
            );
            return result;
        }
        if matches!(self.case, Case::CoinFinalizationReadFailure) {
            let (result, held) = crate::durability::coin_exchange::with_stalled_coin_finalization(
                self.owner.use_item_completion(actor, command, item),
            ).await;
            assert!(held, "actual coin finalization COMMIT response held");
            return result;
        }
        if matches!(self.case, Case::CoinLookupReadAckLost) {
            // The retained lookup writes nothing: a holder refused after it repeats the USE.
            let lookup = UseCommand {
                command_id: command.command_id + 1_000,
                ..command
            };
            let repeats = crate::durability::track_holder_use(async {
                let retained = self.owner.use_coin(actor, lookup, item, true).await;
                assert!(
                    retained.is_none(),
                    "no coin command is retained under this id"
                );
                crate::durability::note_refused_checkout_for_test();
                crate::durability::checkout_refusal_ended_attempt(false)
            })
            .await;
            assert!(
                repeats.is_some(),
                "the coin lookup pass must count as a read"
            );
            let (result, held) = crate::durability::coin_exchange::with_stalled_coin_lookup(
                self.owner.use_item_completion(actor, command, item),
            ).await;
            assert!(held, "read-only coin lookup reached COMMIT without accepting a request");
            return result;
        }
        let result = self
            .owner
            .use_item_completion(actor, command, item)
            .await;
        if matches!(self.case, Case::Gold) && command.command_id == 1 {
            // The connection cache would mask a second owner call. Model an ACK lost
            // before an inventory refresh, so the original handle still names the
            // retired instance when the same command reaches the carried owner again.
            assert_eq!(
                result.as_ref().map(|outcome| outcome.disposition),
                Some(UseDisposition::Committed)
            );
            let replay = self
                .owner
                .use_item_completion(actor, command, item)
                .await;
            assert_eq!(
                replay.map(|outcome| outcome.disposition),
                Some(UseDisposition::Committed)
            );
        }
        if matches!(self.case, Case::CoinCommitted) {
            assert_eq!(
                result.map(|outcome| outcome.disposition),
                Some(UseDisposition::Committed)
            );
            return None;
        }
        result
    }

    async fn drome_use_after_timeout(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
    ) -> Result<Option<UseOutcome>, ()> {
        self.owner.drome_use_after_timeout(actor, command).await
    }

    async fn use_drome_cube(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: UseIntent,
        source: Option<ItemKey>,
    ) -> Result<Option<UseOutcome>, ()> {
        let started = Instant::now();
        let using = async {
            let result = if matches!(self.case, Case::CubeExhausted) {
                // Isolate the second probe. The composed entry reaches Kooldown Aid first.
                self.owner
                    .use_drome_cube_impl(actor, command, intent, source)
                    .await
            } else {
                self.owner
                    .use_drome_cube(actor, command, intent, source)
                    .await
            };
            if matches!(self.case, Case::CubeExhausted | Case::AidProbeExhausted) {
                assert!(started.elapsed() >= COMMAND_HOLDER_WINDOW / 2);
            }
            result
        };
        let holding = match self.case {
            Case::CubeCommitted => {
                crate::gameplay_transport::item_use::drome_cube::test_faults::lose_next_ack();
                return using.await;
            }
            Case::Gold
            | Case::SpellLaneBusy
            | Case::CoinCommitted
            | Case::CoinDefinitiveRollback { .. }
            | Case::CoinLookupReadAckLost
            | Case::CoinFinalizationReadFailure
            | Case::CoinNotApplied
            | Case::CoinAcceptanceAckLost
            | Case::CrystalPackageRecovery
            | Case::CoinGraceExpiry
            | Case::ScrollDefinitionCommitted
            | Case::ScrollHandleCommitted
            | Case::ScrollRuneCommitted
            | Case::ScrollRolledBack
            | Case::ScrollWithoutCapability
            | Case::PlainConsumableBehindReceipt(_) => return using.await,
            Case::CubeShort => Duration::from_millis(100),
            Case::CubeExhausted | Case::AidProbeExhausted => {
                COMMAND_HOLDER_WINDOW + Duration::from_millis(200)
            }
            Case::OrdinaryUse if command.command_id == 1 => {
                COMMAND_HOLDER_WINDOW + Duration::from_millis(200)
            }
            Case::OrdinaryUse => return using.await,
        };
        let mut holder = crate::gameplay_transport::fixture_checkout(self.owner.root.checkout_ready()).expect("fixture holder");
        assert!(!self.owner.root.is_ready());
        let releasing = async {
            tokio::time::sleep(holding).await;
            holder
                .return_to_pool_observed_until(Instant::now() + crate::durability::DB_PASS_DEADLINE)
                .await;
        };
        let (outcome, ()) = join_two(using, releasing).await;
        outcome
    }
}

async fn seed_rat_corpse(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: ExactActorRef,
    native: &NativeGameplayState,
) -> TestResult<[u8; 16]> {
    let reward = native.reward_table().row(RAT).map_err(debug)?;
    let corpse = reward.corpse_item.as_ref().ok_or("pinned Rat corpse definition")?;
    let (rat, death, position) = {
        let mut runtime = owner.runtime.lock().await;
        let player_position = runtime.read_actor_position(player).map_err(debug)?.position();
        let position = MovementLocalPosition {
            x: player_position.x + 1,
            ..player_position
        };
        let rat = runtime
            .admit_pinned_monster_lab_creature(position, RAT, 20)
            .map_err(debug)?;
        runtime
            .commit_monster_lab_damage(rat, b"i14-rat-corpse", 20)
            .map_err(debug)?;
        let mut combat = runtime.borrow_combat_death();
        let death = oteryn_gameplay_entities::project_fixed_one_creature_death(&mut combat, rat)
            .map_err(debug)?
            .occurrence()
            .death_key()
            .map_err(debug)?;
        (rat, death, position)
    };
    let definition = TypedDefinitionRef {
        family: corpse.family.clone(),
        production_key: corpse.production_key.clone(),
        revision_ref: corpse.revision_ref.clone(),
    };
    let cause = ItemMintCause::from_creature_death(
        death,
        definition.clone(),
        CORPSE_MATERIALIZATION_PURPOSE_KEY.into(),
        0,
    )
    .map_err(debug)?;
    let mut candidate = owner
        .root
        .freeze_item_mint(
            owner.character,
            owner.holder,
            ItemMintRequest {
                cause,
                item: definition.clone(),
                quantity: 1,
                ground: GroundPlacement {
                    spatial_position:
                        crate::durability::map_item_mint_audit::map_item_spatial_position(
                            position.x.try_into()?,
                            position.y.try_into()?,
                            position.floor.unsigned_abs().try_into()?,
                        ),
                    corpse_ref: rat.corpse_identity().to_vec(),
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
    let permit = candidate.fresh_death_lane_permit().await;
    let ItemMintOutcome::Committed(corpse) = owner
        .root
        .commit_corpse_mint(&permit, owner.character, owner.holder, &mut candidate, id(41))
        .await
        .map_err(debug)?
    else {
        return Err("failed to mint Rat corpse".into());
    };
    owner
        .runtime
        .lock()
        .await
        .bind_corpse_item(
            rat,
            corpse.item_instance_id,
            &definition.family,
            &definition.production_key,
            &definition.revision_ref,
        )
        .map_err(debug)?;
    Ok(rat.corpse_identity())
}

async fn read_inventory(
    client: &mut DuplexStream,
    corpse: Option<[u8; 16]>,
) -> TestResult<(Vec<ItemEntry>, Option<ItemHandle>)> {
    let mut entries = Vec::new();
    let mut corpse_handle = None;
    loop {
        let bytes = read_frame(client).await?;
        let frame = decode_wire_envelope(&bytes)?;
        if frame.message_type() == MessageType::SnapshotCommit {
            return Ok((entries, corpse_handle));
        }
        if frame.message_type() == MessageType::SnapshotChunk {
            let (_, domains) = decode_snapshot_chunk(frame.payload())?;
            for domain in domains {
                if domain.domain_id == STATE_DOMAIN_CHARACTER_INVENTORY {
                    entries = decode_character_inventory(domain.payload)
                        .map_err(debug)?
                        .entries;
                }
                if let Some(corpse) = corpse
                    && domain.domain_id == STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY
                {
                    let spatial =
                        decode_world_spatial_entities_snapshot_with_item_handles(domain.payload)
                            .map_err(debug)?;
                    corpse_handle = spatial.entities.iter().find_map(|entity| match entity.detail {
                        EntityDetail::Object { item_handle, .. }
                        | EntityDetail::ObjectWithAppearance { item_handle, .. }
                            if entity.entity.identity == corpse => item_handle,
                        _ => None,
                    });
                }
            }
        }
    }
}

async fn assert_gold_wire(
    client: &mut DuplexStream,
    inventory: &[oteryn_protocol_oteryn::item_view::ItemEntry],
    gold: NonZeroU32,
) -> TestResult {
    let target = |count| {
        inventory
            .iter()
            .find(|entry| entry.item_definition_ref == gold && entry.count.get() == count)
            .map(|entry| UseTarget::Item(entry.handle))
    };
    let full = target(100).ok_or("full gold stack")?;
    let short = target(99).ok_or("short gold stack")?;
    send_use(client, 1, 1, full.clone()).await?;
    assert_eq!(
        read_use(client, 1).await?,
        (CommandStatus::Accepted, UseDisposition::Committed)
    );
    send_use(client, 1, 1, full).await?;
    assert_eq!(
        read_use(client, 1).await?,
        (CommandStatus::DuplicateReplay, UseDisposition::Committed)
    );
    send_use(client, 1, 2, short).await?;
    assert_eq!(
        read_use(client, 2).await?,
        (CommandStatus::Accepted, UseDisposition::NotPossible)
    );
    client.shutdown().await?;
    Ok(())
}

async fn assert_no_use_result(client: &mut DuplexStream) -> TestResult {
    loop {
        match read_frame(client).await {
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|io| io.kind() == std::io::ErrorKind::UnexpectedEof) =>
            {
                break;
            }
            Err(error) => return Err(error),
            Ok(bytes) => assert_ne!(
                decode_wire_envelope(&bytes)?.message_type(),
                MessageType::CommandResult
            ),
        }
    }
    client.shutdown().await?;
    Ok(())
}

async fn send_use(
    client: &mut DuplexStream,
    generation: u64,
    command_id: u64,
    target: UseTarget,
) -> TestResult {
    let payload = encode_item_use_intent(&UseIntent {
        target,
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let frame = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type: COMMAND_TYPE_USE_INTENT,
            payload: &payload,
        },
    )?;
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    Ok(())
}

async fn read_use(
    client: &mut DuplexStream,
    command_id: u64,
) -> TestResult<(CommandStatus, UseDisposition)> {
    loop {
        let bytes = read_frame(client).await?;
        let frame = decode_wire_envelope(&bytes)?;
        if frame.message_type() == MessageType::CommandResult {
            let result = decode_command_result(frame.payload())?;
            assert_eq!(result.command_id, command_id);
            return Ok((
                result.status,
                decode_use_result(result.payload).map_err(debug)?,
            ));
        }
    }
}
