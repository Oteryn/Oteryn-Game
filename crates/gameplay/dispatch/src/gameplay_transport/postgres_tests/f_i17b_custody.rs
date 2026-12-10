//! Hotkey unequip through the composed gameplay owner and real PostgreSQL custody.
use super::e2e_eqp_wire as wire;
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::RecoverySource;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::{Dependencies, TestResult, item_look_fixtures, prepare_current_session};
use crate::foundation::{MovementLocalPosition, WorldId};
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, IDLE_LIVENESS, UseCommand, serve_admitted,
};
use crate::gameplay_transport::{ComposedFreshAdmission, equipment_move::BEFORE_EQUIPMENT_CUSTODY};
use crate::gameplay_transport::{ReceiptOutcome, hotkey_equip, item_fence_of};
use oteryn_protocol_oteryn::{hotkey_equip::Request, item_view::ItemMoveOutcome};
use std::{num::NonZeroU32, sync::Arc, time::Duration};
use tokio::sync::Notify;

const SWORD: &str = "oteryn:item.tibia.i3264";
const BACKPACK: &str = "oteryn:item.tibia.i2854";
const FILLER: &str = "oteryn:item.tibia.i3031";
const QUIVER: &str = "oteryn:item.tibia.i35562";

#[derive(Clone, Copy)]
enum Attempt {
    Toggle,
    ReplaceSession,
    RevokeDestination,
    QuiverOverflow,
    LoseAck,
}

#[test]
fn full_main_backpack_refuses_worn_toggle_without_moving_either_copy() -> TestResult {
    scenario(
        "full_main_backpack_refuses_worn_toggle_without_moving_either_copy",
        None,
        true,
        Attempt::Toggle,
        ItemMoveOutcome::NoRoom,
    )
}

#[test]
fn full_managed_bag_refuses_worn_toggle_without_moving_either_copy() -> TestResult {
    scenario(
        "full_managed_bag_refuses_worn_toggle_without_moving_either_copy",
        Some(20),
        false,
        Attempt::Toggle,
        ItemMoveOutcome::NoRoom,
    )
}

#[test]
fn worn_copy_returns_to_managed_bag_when_main_is_full_and_spare_is_carried() -> TestResult {
    // Crystal 201189f8 src/game/game.cpp:3754-3756 selects a carried spare first.
    // Oteryn's D1 follows Canary 52550d5e src/game/game.cpp:4210 and toggles the
    // worn copy first. Crystal game.cpp:3755 supplies the managed return path.
    scenario(
        "worn_copy_returns_to_managed_bag_when_main_is_full_and_spare_is_carried",
        Some(0),
        true,
        Attempt::Toggle,
        ItemMoveOutcome::Moved,
    )
}

#[test]
fn revoked_managed_bag_uses_configured_main_backpack_fallback() -> TestResult {
    // Crystal 201189f8 src/game/game.cpp:3361-3372 uses the main backpack
    // when the managed destination is gone and fallback is configured.
    scenario(
        "revoked_managed_bag_uses_configured_main_backpack_fallback",
        Some(0),
        false,
        Attempt::RevokeDestination,
        ItemMoveOutcome::Moved,
    )
}

#[test]
fn hotkey_quiver_fallback_refuses_backpack_subtree_overflow() -> TestResult {
    scenario(
        "hotkey_quiver_fallback_refuses_backpack_subtree_overflow",
        Some(0),
        false,
        Attempt::QuiverOverflow,
        ItemMoveOutcome::NoRoom,
    )
}

#[test]
fn stale_unequip_waiting_at_custody_cannot_move_the_worn_item() -> TestResult {
    scenario(
        "stale_unequip_waiting_at_custody_cannot_move_the_worn_item",
        Some(0),
        false,
        Attempt::ReplaceSession,
        ItemMoveOutcome::Rejected,
    )
}

#[test]
fn lost_unequip_ack_replays_after_reconnect_with_new_bag_handle() -> TestResult {
    scenario(
        "lost_unequip_ack_replays_after_reconnect_with_new_bag_handle",
        Some(0),
        false,
        Attempt::LoseAck,
        ItemMoveOutcome::Moved,
    )
}

fn scenario(
    name: &'static str,
    managed_entries: Option<u8>,
    full_main: bool,
    attempt: Attempt,
    expected: ItemMoveOutcome,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run(name, move || {
        run(async |admin| {
            let harness =
                Harness::create_with_admission_seed(admin, "i17b_custody", true, false).await?;
            prepare_current_session(&harness).await?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, pin) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    world,
                    "content-1",
                )?;
            let generation = controller.active().ok_or("active generation")?;
            let quiver_overflow = matches!(attempt, Attempt::QuiverOverflow);
            let revoked_destination =
                matches!(attempt, Attempt::RevokeDestination | Attempt::QuiverOverflow);
            let (worn_key, worn_slot) = if quiver_overflow {
                (QUIVER, 6_i16)
            } else {
                (SWORD, 5_i16)
            };
            let reference = generation
                .native_gameplay()
                .ok_or("native gameplay")?
                .item_index()
                .ok_or("item index")?
                .definition_ref("Item", worn_key, "definition-r1")
                .ok_or("worn item reference")?;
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
            let mut owner = deps.owner(&harness, &authority);
            owner.active_generation = Some(generation);
            let recovery = if matches!(attempt, Attempt::LoseAck) {
                Some(RecoverySource::start(&harness).await?)
            } else {
                None
            };
            if let Some(recovery) = &recovery {
                owner.evidence = &recovery.evidence;
            }
            deps.initialize(&owner).await;
            let mut admitted = deps.admitted;
            let session = admitted.game_session_id;
            let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                harness.root.clone(),
            )
            .current_session_at(session)
            .await?
            .0;
            deps.runtime
                .lock()
                .await
                .bind_attacker_lease(deps.actor, session, current.current_character_lease())
                .map_err(debug)?;
            let fence = item_fence_of(current).ok_or("item fence")?;
            admitted.item_fence = Some(fence);
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.continuity.selected_capabilities =
                crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                    crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES,
                    &[4, 6, 12, 14, 39, 179, 180],
                )
                .ok_or("hotkey carried capabilities")?;
            let command = UseCommand {
                game_session_id: session,
                command_id: 1,
                item_fence: Some(fence),
            };
            let mut entries = vec![(SWORD, 1)];
            if managed_entries.is_some() {
                entries.push((BACKPACK, 1));
            }
            if full_main {
                entries.resize(20, (FILLER, 1));
            }
            if quiver_overflow {
                entries.resize(20, (BACKPACK, 1));
            }
            item_look_fixtures::seed_main_backpack(&harness, &entries).await?;
            let pool = &harness.pool;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(generation.identity().server_artifact_digest().as_slice())
                .bind(generation.identity().client_artifact_digest().as_slice())
                .bind(frame_digest.as_slice()).execute(pool).await?;
            let mut tx = pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
                .bind(id(41).as_slice()).execute(&mut *tx).await?;
            sqlx::raw_sql(sqlx::AssertSqlSafe(
                crate::durability::item_fee_burn::test_support::item(
                    110,
                    worn_key,
                    "definition-r1",
                    1,
                ),
            ))
            .execute(&mut *tx)
            .await?;
            sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,$4,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($2,'hex')::uuid)")
                .bind(id(41).as_slice()).bind(id(110).as_slice()).bind(id(42).as_slice()).bind(worn_slot).execute(&mut *tx).await?;
            if let Some(count) = managed_entries {
                sqlx::query("INSERT INTO game_character_quick_loot_settings(character_id,unassigned_container_id,fallback_to_main,committed_character_revision) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,1)")
                    .bind(id(41).as_slice()).bind(id(72).as_slice()).bind(revoked_destination).execute(&mut *tx).await?;
                for offset in 0..count {
                    let seed = 120 + offset;
                    sqlx::raw_sql(sqlx::AssertSqlSafe(
                        crate::durability::item_fee_burn::test_support::item(
                            seed,
                            FILLER,
                            "definition-r1",
                            1,
                        ),
                    ))
                    .execute(&mut *tx)
                    .await?;
                    sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,encode($1,'hex')::uuid)")
                        .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice())
                        .bind(i64::from(offset) + 1).execute(&mut *tx).await?;
                }
            }
            if revoked_destination {
                let revoked = sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid")
                    .bind(id(72).as_slice()).execute(&mut *tx).await?;
                assert_eq!(revoked.rows_affected(), 1);
                sqlx::query("INSERT INTO game_item_character_inbox_locations(item_instance_id,character_id,world_id,ordinal) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1)")
                    .bind(id(72).as_slice()).bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&mut *tx).await?;
            }
            if quiver_overflow {
                seed_quiver_overflow(&mut tx).await?;
            }
            tx.commit().await?;
            let values_before = super::antidup::totals(pool).await?;
            let request = Request {
                definition: reference,
            };
            let execute =
                || hotkey_equip::execute(&owner, deps.actor, command, request, true, None);
            match attempt {
                Attempt::Toggle | Attempt::RevokeDestination => {
                    assert_eq!(execute().await, Ok(ReceiptOutcome::Committed(expected)))
                }
                Attempt::QuiverOverflow => {
                    assert_eq!(backpack_descendants(pool).await?, 499);
                    harness
                        .root
                        .read_item_use_inventory(&authority, &harness.node, fence)
                        .await
                        .map_err(debug)?;
                    let outcome = execute().await;
                    let descendants = backpack_descendants(pool).await?;
                    let inventory = harness
                        .root
                        .read_item_use_inventory(&authority, &harness.node, fence)
                        .await
                        .map(|_| ())
                        .map_err(|error| format!("{error:?}"));
                    assert_eq!(
                        (outcome, descendants, inventory),
                        (Ok(ReceiptOutcome::Committed(expected)), 499, Ok(())),
                    );
                    let ammunition: Vec<i64> = sqlx::query_scalar(
                        "SELECT i.quantity FROM game_item_nested_entries n
                         JOIN game_item_instances i USING (item_instance_id)
                         WHERE n.parent_item_instance_id=encode($1,'hex')::uuid
                         ORDER BY n.placement_ordinal",
                    )
                    .bind(id(110).as_slice())
                    .fetch_all(pool)
                    .await?;
                    assert_eq!(ammunition, [100, 100]);
                }
                Attempt::ReplaceSession => {
                    let ready = Arc::new(Notify::new());
                    let resume = Arc::new(Notify::new());
                    let replace = async {
                        ready.notified().await;
                        super::antidup::relogin(&harness, admitted).await?;
                        resume.notify_one();
                        Ok::<_, Box<dyn std::error::Error>>(())
                    };
                    let toggle = async {
                        Ok(BEFORE_EQUIPMENT_CUSTODY
                            .scope((ready.clone(), resume.clone()), execute())
                            .await)
                    };
                    let (outcome, ()) = tokio::time::timeout(Duration::from_secs(30), async {
                        tokio::try_join!(toggle, replace)
                    })
                    .await??;
                    assert_eq!(outcome, Ok(ReceiptOutcome::Committed(expected)));
                }
                Attempt::LoseAck => {
                    let bag = generation
                        .native_gameplay()
                        .and_then(|native| native.item_index())
                        .and_then(|index| index.definition_ref("Item", BACKPACK, "definition-r1"))
                        .ok_or("managed bag reference")?;
                    replay_lost_ack(pool, &owner, admitted, request, bag).await?;
                }
            }
            let moved = expected == ItemMoveOutcome::Moved;
            let main = moved && matches!(attempt, Attempt::RevokeDestination);
            let custody: (i64, i64, i64, i64, i64, i64, i64) = sqlx::query_as(
                "SELECT
                 (SELECT count(*) FROM game_character_equipment_slots WHERE item_instance_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid AND slot=$6),
                 (SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid AND parent_item_instance_id=encode($5,'hex')::uuid AND placement_ordinal=2),
                 (SELECT count(*) FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid AND parent_item_instance_id=encode($3,'hex')::uuid AND placement_ordinal=1),
                 (SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=encode($4,'hex')::uuid AND parent_item_instance_id=encode($5,'hex')::uuid AND placement_ordinal=1),
                 (SELECT count(*) FROM game_character_equipment_receipts),
                 (SELECT count(*) FROM game_character_equipment_audit_outbox),
                 (SELECT revision::bigint FROM game_character_equipment_state WHERE character_id=encode($2,'hex')::uuid)"
            ).bind(id(110).as_slice()).bind(id(41).as_slice()).bind(id(72).as_slice())
                .bind(id(71).as_slice()).bind(id(70).as_slice()).bind(worn_slot).fetch_one(pool).await?;
            assert_eq!(
                custody,
                (
                    i64::from(!moved),
                    i64::from(main),
                    i64::from(moved && !main),
                    1,
                    i64::from(moved),
                    i64::from(moved),
                    1 + i64::from(moved),
                )
            );
            assert_eq!(super::antidup::totals(pool).await?, values_before);
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

async fn seed_quiver_overflow(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>) -> TestResult {
    // The backpack has 19 direct entries. Add 24 branches of one bag and 19 coins
    // each, spread across the 18 direct bags, and two ammunition stacks in the quiver.
    let seeded = sqlx::query(
        "WITH branches AS (
            SELECT b, e.item_instance_id AS parent
            FROM generate_series(0, 23) b JOIN game_item_container_entries e
              ON e.parent_item_instance_id=encode($1,'hex')::uuid
             AND e.placement_ordinal=3+b%18
         ), seeds AS (
            SELECT ('00000000-0000-7000-8000-' || lpad((20*b+n)::text,12,'0'))::uuid AS item,
                   CASE WHEN n=0 THEN parent ELSE
                     ('00000000-0000-7000-8000-' || lpad((20*b)::text,12,'0'))::uuid END AS parent,
                   CASE WHEN n=0 THEN 1+b/18 ELSE n END AS ordinal,
                   CASE WHEN n=0 THEN $4 ELSE $5 END AS definition, 1 AS quantity
            FROM branches CROSS JOIN generate_series(0, 19) n
            UNION ALL
            SELECT ('00000000-0000-7000-8000-' || lpad((480+n)::text,12,'0'))::uuid,
                   encode($2,'hex')::uuid, n, 'oteryn:item.tibia.i3447', 100
            FROM generate_series(1, 2) n
         ), minted AS (
            INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
                definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
            SELECT item,encode($3,'hex')::uuid,'Item',definition,'definition-r1',quantity,1,item
            FROM seeds RETURNING item_instance_id, world_id
         )
         INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,
             placement_ordinal,placed_transaction_id)
         SELECT s.item,m.world_id,s.parent,s.ordinal,s.item
         FROM seeds s JOIN minted m ON m.item_instance_id=s.item",
    )
    .bind(id(70).as_slice())
    .bind(id(110).as_slice())
    .bind(id(42).as_slice())
    .bind(BACKPACK)
    .bind(FILLER)
    .execute(&mut **tx)
    .await?;
    assert_eq!(seeded.rows_affected(), 482);
    Ok(())
}

async fn backpack_descendants(pool: &sqlx::PgPool) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE descendants(item) AS (
            SELECT item_instance_id FROM game_item_container_entries
            WHERE parent_item_instance_id=encode($1,'hex')::uuid
            UNION ALL
            SELECT n.item_instance_id FROM descendants d
            JOIN game_item_nested_entries n ON n.parent_item_instance_id=d.item
         ) SELECT count(*) FROM descendants",
    )
    .bind(id(70).as_slice())
    .fetch_one(pool)
    .await?)
}

async fn replay_lost_ack(
    pool: &sqlx::PgPool,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    request: Request,
    bag: NonZeroU32,
) -> TestResult {
    use oteryn_protocol_oteryn::hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP;
    let generation = admitted.continuity.connection_generation;
    let ordinal = admitted.continuity.next_command_id;
    let payload = request.encode();
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let (end, ack_lost) = crate::durability::character_equipment::with_lost_equipment_move_ack(
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
        )
        .await;
        drop(server);
        assert!(
            ack_lost,
            "unequip committed before losing its acknowledgement"
        );
        wire::disconnected(end, "original unequip")
    };
    let driving = async {
        let inventory = wire::read_inventory_snapshot(&mut client, generation).await?;
        let [worn] = inventory.equipment.as_slice() else {
            return Err("expected a single worn sword".into());
        };
        assert_eq!(worn.item.item_definition_ref, request.definition);
        let bag_handle = inventory
            .entries
            .iter()
            .find(|item| item.item_definition_ref == bag)
            .ok_or("initial managed bag handle")?
            .handle;
        wire::send_command(
            &mut client,
            generation,
            ordinal,
            COMMAND_TYPE_HOTKEY_EQUIP,
            &payload,
        )
        .await?;
        wire::assert_no_result(&mut client, ordinal).await?;
        Ok::<_, Box<dyn std::error::Error>>(bag_handle)
    };
    let (lost, old_handle) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serving, driving)
    })
    .await??;
    let reference = wire::command_ref(lost, ordinal)?;
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );
    wire::publish_loss(owner, lost).await?;
    let token = RecoverySource::token(72)?;
    let (_, inventory, reply) = wire::signed_successor(
        pool,
        owner,
        lost,
        (72, &token),
        &wire::Replay {
            ordinal,
            kind: COMMAND_TYPE_HOTKEY_EQUIP,
            payload: &payload,
            target: Some((bag, request.definition)),
        },
    )
    .await?;
    assert_eq!(
        reply,
        oteryn_protocol_oteryn::item_view::encode_item_move_result(ItemMoveOutcome::Moved)
            .map_err(debug)?
    );
    assert!(inventory.equipment.is_empty());
    let new_handle = inventory
        .entries
        .iter()
        .find(|item| item.item_definition_ref == bag)
        .ok_or("successor managed bag handle")?
        .handle;
    assert_ne!(old_handle, new_handle);
    Ok(())
}
