use super::*;

use crate::foundation::ExactActorRef;

use crate::gameplay_transport::connection::UseCommand;

use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::ItemWeightLookup;
use crate::gameplay_transport::item_move::{
    EquipmentMove, EquipmentMoveResult, LoopMove, LoopMoveRefusal, LoopMoveResult, LoopTarget,
};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
use oteryn_protocol_oteryn::item_view::durable_slot;
use oteryn_protocol_oteryn::world_spatial_entities::{
    DeltaSidecar, EntityFields, decode_world_spatial_entities_delta_with_sidecar,
};

use crate::gameplay_transport::item_view::ItemKey;

use std::time::Duration;

async fn budget(h: &Harness, item: u8) -> TestResult<Option<i64>> {
    Ok(sqlx::query_scalar("SELECT remaining_ms FROM game_item_imbuements WHERE item_instance_id=encode($1,'hex')::uuid AND slot=0")
        .bind(id(item).as_slice()).fetch_optional(&h.pool).await?)
}

async fn capacity_read_releases_clock(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<InventoryCapacity> {
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("spell lane")?;
    let mut lock = h.pool.begin().await?;
    sqlx::query("LOCK TABLE game_item_imbuements IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *lock)
        .await?;
    let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *lock)
        .await?;
    let probe = async {
        let available = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let waiting: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_stat_activity
                     WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid)))",
                )
                .bind(blocker)
                .fetch_one(&h.pool)
                .await?;
                if waiting {
                    return Ok::<_, sqlx::Error>(
                        owner.states.timed_items.imbuement_clocks_available(),
                    );
                }
            }
        })
        .await??;
        Ok::<_, Box<dyn std::error::Error>>(available)
    };
    let (capacity, clock_available) =
        tokio::join!(owner.observe_inventory_capacity(admitted), async {
            let available = probe.await;
            lock.rollback().await?;
            available
        });
    drop(permit);
    assert!(
        clock_available?,
        "an item move holding the spell lane must be able to snapshot imbuements during capacity SQL"
    );
    capacity.ok_or_else(|| "base capacity".into())
}

async fn equip(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    actor: ExactActorRef,
    command_id: u64,
    equip: bool,
) -> TestResult {
    let request = if equip {
        EquipmentMove::Equip {
            item: ItemKey::Instance(id(71)),
            to: EquipmentSlot::RightHand,
        }
    } else {
        EquipmentMove::Unequip {
            item: ItemKey::Instance(id(71)),
            from: EquipmentSlot::RightHand,
        }
    };
    let result = owner
        .move_equipment(
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: admitted.item_fence,
            },
            request,
        )
        .await;
    assert!(
        matches!(result, EquipmentMoveResult::Committed),
        "{result:?}"
    );
    Ok(())
}

async fn capacity_frame(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<InventoryCapacity> {
    use oteryn_protocol_oteryn::{MessageType, decode_state_delta, decode_wire_envelope};
    let fields = EntityFields::selected(admitted.continuity.selected_capabilities.as_slice());
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let reading = async {
        loop {
            let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() != MessageType::StateDelta {
                continue;
            }
            let delta = decode_state_delta(envelope.payload())?;
            if delta.domain_id
                == oteryn_protocol_oteryn::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY
                && delta.delta_type == 2
                && let (_, _, Some(DeltaSidecar::InventoryCapacity(capacity))) =
                    decode_world_spatial_entities_delta_with_sidecar(delta.payload, fields)
                        .map_err(debug)?
            {
                return Ok(capacity);
            }
        }
    };
    tokio::select! {
        result = tokio::time::timeout(Duration::from_secs(10), reading) => result?,
        end = serving => Err(format!("connection ended before sending capacity: {end:?}").into()),
    }
}

pub(in super::super) enum Case {
    Replay,
    WornRead,
    BlockedCheckpoint,
    ExpiryRefreshTimeout,
    UnequipReadTimeout,
    DeathProtection,
}

async fn enter_combat(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    actor: ExactActorRef,
) {
    let runtime = owner.runtime.lock().await;
    owner.states.attack.lock().await.record_hit_taken(
        &runtime,
        actor,
        admitted.game_session_id,
        owner.owner_now(),
    );
}

async fn protection(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    actor: ExactActorRef,
    kind: crate::content::ReferenceResistanceKind,
) -> TestResult<Option<i64>> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let state = states
        .get(&runtime, actor, admitted.game_session_id)
        .ok_or("protection state")?;
    Ok(state.equipped_element_protection(kind).map(|p| p.numerator))
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    sword_ref: NonZeroU32,
    admitted: AdmittedSession,
    actor: ExactActorRef,
    case: Case,
) -> TestResult {
    // Worn lifetimes are fixture provisioning only; equipment moves, reads and expiry
    // below run through the same production owners as the wire command.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_item_imbuements SET category=3,imbuement_key='oteryn:imbuement.snake_skin',tier=3 WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(71).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_imbuements(item_instance_id,slot,category,imbuement_key,imbuement_revision,tier,remaining_ms,applying_occurrence_id,applying_transaction_id) VALUES(encode($1,'hex')::uuid,1,19,'oteryn:imbuement.slash','r1',3,1000,game_character_uuid_v7(),game_character_uuid_v7())")
        .bind(id(71).as_slice()).execute(&mut *tx).await?;
    let death_armor = id(190);
    if matches!(case, Case::DeathProtection) {
        let armor_slot = durable_slot(EquipmentSlot::Armor).ok_or("durable armor slot")?;
        // Lich Shroud belongs on eligible armor. The sword's two slots
        // already contain the shared Snake Skin and Slash setup.
        sqlx::query(
            "INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
             VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i3358','definition-r1',1,1,game_character_uuid_v7())",
        )
        .bind(death_armor.as_slice())
        .bind(id(42).as_slice())
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id)
             VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,encode($4,'hex')::uuid,game_character_uuid_v7())",
        )
        .bind(id(41).as_slice())
        .bind(i16::from(armor_slot))
        .bind(death_armor.as_slice())
        .bind(id(42).as_slice())
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO game_item_imbuements(item_instance_id,slot,category,imbuement_key,imbuement_revision,tier,remaining_ms,applying_occurrence_id,applying_transaction_id) VALUES(encode($1,'hex')::uuid,0,2,'oteryn:imbuement.lich_shroud','r1',3,1000,game_character_uuid_v7(),game_character_uuid_v7())")
            .bind(death_armor.as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    // The real imbuement dispatch reads the fixture lifetime before it enters equipment.
    let (admitted, _, reply) = exchange(
        owner,
        sword_ref,
        admitted,
        1,
        Some(ImbuementAction::Query),
        true,
    )
    .await?;
    assert_eq!(
        reply.and_then(|r| r.window).ok_or("window")?.applied[0].remaining_ms,
        1000
    );
    let base = capacity_read_releases_clock(h, owner, admitted).await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let snake_initial = if matches!(case, Case::BlockedCheckpoint) {
        let remaining = 120_000_i64;
        sqlx::query("UPDATE game_item_imbuements SET remaining_ms=$2 WHERE item_instance_id=encode($1,'hex')::uuid AND slot=0")
            .bind(id(71).as_slice()).bind(remaining).execute(&mut *tx).await?;
        remaining
    } else {
        1_000
    };
    // Featherweight lives on the main backpack, which is owned separately from hand slots.
    sqlx::query("INSERT INTO game_item_imbuements(item_instance_id,slot,category,imbuement_key,imbuement_revision,tier,remaining_ms,applying_occurrence_id,applying_transaction_id) VALUES(encode($1,'hex')::uuid,0,8,'oteryn:imbuement.featherweight','r1',1,72000000,game_character_uuid_v7(),game_character_uuid_v7())")
        .bind(id(70).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let f = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "current fence")?
        .ok_or("session")?;
    assert!(
        !owner
            .root
            .read_worn_imbuements(owner.character, owner.holder, f)
            .await
            .map_err(debug)?
            .is_empty(),
        "worn reader"
    );
    assert!(
        owner
            .checkpoint_timed_equipment(actor, admitted.game_session_id, true)
            .await,
        "initial clock"
    );
    owner.tick_timed_items().await;
    owner.clock_origin -= Duration::from_secs(2);
    owner.tick_timed_items().await;
    assert_eq!(
        budget(h, 71).await?,
        Some(snake_initial),
        "inventory pauses combat budget"
    );
    assert!(
        budget(h, 70).await?.is_some_and(|n| n < 72_000_000),
        "worn backpack consumes without combat"
    );
    equip(owner, admitted, actor, 100, true).await?;
    owner.clock_origin -= Duration::from_secs(2);
    owner.tick_timed_items().await;
    assert_eq!(
        budget(h, 71).await?,
        Some(snake_initial),
        "equipped but out of fight pauses"
    );
    {
        use crate::content::ReferenceResistanceKind as Kind;
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states
            .get(&runtime, actor, admitted.game_session_id)
            .ok_or("protection state")?;
        assert_eq!(
            state
                .equipped_element_protection(Kind::Earth)
                .map(|p| p.numerator),
            Some(15)
        );
        assert_eq!(
            state
                .owned_skill_adjustments(owner.owner_now().get())
                .map_err(debug)?
                .adjust_skill(10, 2),
            Some(14)
        );
    }
    use crate::content::ReferenceResistanceKind as Kind;
    match case {
        Case::WornRead => {
            let _permit = owner
                .optional_spell_lane_permit()
                .await
                .ok_or("spell lane")?;
            let mut lock = h.pool.begin().await?;
            sqlx::query("LOCK TABLE game_item_imbuements IN ACCESS EXCLUSIVE MODE")
                .execute(&mut *lock)
                .await?;
            let settled = owner
                .root
                .with_periodic_lock_budget(owner.checkpoint_timed_equipment(
                    actor,
                    admitted.game_session_id,
                    true,
                ))
                .await;
            lock.rollback().await?;
            assert!(!settled, "worn read timed out");
            assert_eq!(
                protection(owner, admitted, actor, Kind::Earth).await?,
                Some(15),
                "worn read timeout must preserve installed Snake Skin"
            );
            return Ok(());
        }
        Case::DeathProtection => {
            assert_eq!(
                protection(owner, admitted, actor, Kind::Death).await?,
                Some(10)
            );
            enter_combat(owner, admitted, actor).await;
            owner.clock_origin -= Duration::from_secs(2);
            owner.tick_timed_items().await;
            assert_eq!(protection(owner, admitted, actor, Kind::Death).await?, None);
            let expired: bool = sqlx::query_scalar("SELECT NOT EXISTS(SELECT 1 FROM game_item_imbuements WHERE item_instance_id=encode($1,'hex')::uuid AND category=2)")
                .bind(death_armor.as_slice()).fetch_one(&h.pool).await?;
            assert!(expired, "expiry frees the Lich Shroud slot");
            return Ok(());
        }
        Case::BlockedCheckpoint => {
            use std::sync::atomic::Ordering::Relaxed;
            let time = &owner.states.test_owner_time;
            time.store(owner.owner_now().get() + 1, Relaxed);
            let _permit = owner
                .optional_spell_lane_permit()
                .await
                .ok_or("spell lane")?;
            let mut lock = h.pool.begin().await?;
            sqlx::query("LOCK TABLE game_item_imbuement_checkpoints IN ACCESS EXCLUSIVE MODE")
                .execute(&mut *lock)
                .await?;
            let checkpoint = || {
                owner
                    .root
                    .with_periodic_lock_budget(owner.checkpoint_timed_equipment(
                        actor,
                        admitted.game_session_id,
                        true,
                    ))
            };
            time.fetch_add(2_000_000, Relaxed);
            assert!(!checkpoint().await, "Featherweight checkpoint blocked");
            assert!(
                !owner
                    .root
                    .read_worn_imbuements(owner.character, owner.holder, f)
                    .await
                    .map_err(debug)?
                    .is_empty()
            );
            enter_combat(owner, admitted, actor).await;
            time.fetch_add(45_000_000, Relaxed);
            assert!(
                !checkpoint().await,
                "the Featherweight receipt remains pending"
            );
            assert_eq!(
                protection(owner, admitted, actor, Kind::Earth).await?,
                Some(15)
            );
            enter_combat(owner, admitted, actor).await;
            time.fetch_add(14_999_999, Relaxed);
            assert_eq!(
                protection(owner, admitted, actor, Kind::Earth).await?,
                Some(15)
            );
            time.fetch_add(1, Relaxed);
            assert_eq!(protection(owner, admitted, actor, Kind::Earth).await?, None);
            time.fetch_add(30_000_000, Relaxed);
            assert!(!checkpoint().await);
            let saved = budget(h, 71).await?.ok_or("Snake Skin durable budget")?;
            assert_eq!(saved, snake_initial);
            lock.rollback().await?;

            // Simulate the volatile owner being lost before any blocked receipt commits.
            owner.states.timed_items.imbuement_clocks().clear();
            assert!(checkpoint().await, "reload from the durable remainder");
            let restored = budget(h, 71).await?.ok_or("Snake Skin restored")?;
            let bound =
                i64::try_from(oteryn_gameplay_items::imbuement::IMBUEMENT_CHECKPOINT_INTERVAL_MS)?;
            assert!(restored - (snake_initial - bound) <= bound);
            assert_eq!(
                protection(owner, admitted, actor, Kind::Earth).await?,
                Some(15)
            );
            return Ok(());
        }
        Case::ExpiryRefreshTimeout => {
            use crate::gameplay_transport::timed_item_clock::FAIL_CLOCK_EFFECTS_REFRESH;
            enter_combat(owner, admitted, actor).await;
            owner.clock_origin -= Duration::from_secs(2);
            let _permit = owner
                .optional_spell_lane_permit()
                .await
                .ok_or("spell lane")?;
            let settled = FAIL_CLOCK_EFFECTS_REFRESH
                .scope(
                    (),
                    owner.checkpoint_timed_equipment(actor, admitted.game_session_id, true),
                )
                .await;
            assert!(!settled, "post-delete refresh failed");
            assert_eq!(budget(h, 71).await?, None, "expiry committed");
            assert_eq!(protection(owner, admitted, actor, Kind::Earth).await?, None);
            return Ok(());
        }
        Case::UnequipReadTimeout => {
            use crate::gameplay_transport::equipment_move::BEFORE_EQUIPMENT_CUSTODY;
            use crate::gameplay_transport::imbuement_clock::FAIL_NEXT_WORN_IMBUEMENT_READ;
            use std::cell::Cell;
            use std::sync::{Arc, atomic::Ordering::Relaxed};
            use tokio::sync::Notify;

            let time = &owner.states.test_owner_time;
            time.store(owner.owner_now().get() + 1, Relaxed);
            enter_combat(owner, admitted, actor).await;
            let ready = Arc::new(Notify::new());
            let resume = Arc::new(Notify::new());
            let advance = async {
                ready.notified().await;
                // The forced pre-move checkpoint has finished. This debt
                // must be part of the custody commit itself.
                time.fetch_add(200_000, Relaxed);
                FAIL_NEXT_WORN_IMBUEMENT_READ.with(|fail| fail.set(true));
                resume.notify_one();
            };
            FAIL_NEXT_WORN_IMBUEMENT_READ
                .scope(
                    Cell::new(false),
                    BEFORE_EQUIPMENT_CUSTODY.scope((ready.clone(), resume.clone()), async {
                        tokio::time::timeout(Duration::from_secs(10), async {
                            let (result, ()) =
                                tokio::join!(equip(owner, admitted, actor, 101, false), advance);
                            result
                        })
                        .await?
                    }),
                )
                .await?;
            assert_eq!(
                budget(h, 71).await?,
                Some(800),
                "custody committed the last combat debit"
            );
            assert_eq!(protection(owner, admitted, actor, Kind::Earth).await?, None);
            assert!(
                owner
                    .states
                    .timed_items
                    .imbuement_clocks()
                    .get(&admitted.game_session_id)
                    .is_some_and(|clock| clock.pending.is_none())
            );
            equip(owner, admitted, actor, 102, true).await?;
            assert!(
                owner
                    .stop_timed_actor(actor, admitted.game_session_id)
                    .await
            );
            return Ok(());
        }
        Case::Replay => {}
    }

    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native gameplay")?;
    let unit = NativeItemWeights(native)
        .weight_of(&TypedDefinitionRef {
            family: "Item".into(),
            production_key: GOLD_INGOT.into(),
            revision_ref: "definition-r1".into(),
        })
        .map_err(debug)?;
    // Fill to the last whole ingot below the base limit, leaving one ingot on the ground.
    let extra = base.free / unit;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE game_item_instances SET quantity=$2 WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(72).as_slice())
    .bind(i64::from(2 + extra))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let move_ingot = async |owner: &ComposedFreshAdmission<'_, '_, '_>, command_id, target| {
        owner
            .move_loop_item(
                actor,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id,
                    item_fence: admitted.item_fence,
                },
                LoopMove {
                    item: ItemKey::Instance(id(73)),
                    count: None,
                    target,
                    slot: None,
                },
            )
            .await
    };
    assert_eq!(
        move_ingot(
            owner,
            110,
            LoopTarget::Ground(WorldTilePosition {
                x: 7,
                y: 0,
                floor: -7
            })
        )
        .await,
        LoopMoveResult::Committed
    );
    let active = owner
        .observe_inventory_capacity(admitted)
        .await
        .ok_or("active capacity")?;
    let free = base.free % unit;
    assert!(free < unit && active.free >= unit);
    // Charge the wear of the setup above, so the failing debit starts here.
    let settle_started = std::time::Instant::now();
    assert!(
        owner
            .checkpoint_timed_equipment(actor, admitted.game_session_id, true)
            .await,
        "settle before the failure"
    );
    let settle_finished = std::time::Instant::now();
    // Inject a real transaction failure. Featherweight pauses while its unchanged
    // request is retried.
    sqlx::raw_sql("CREATE FUNCTION imbuetime_fail() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'checkpoint failure'; END $$; CREATE CONSTRAINT TRIGGER imbuetime_fail AFTER INSERT ON game_item_imbuement_checkpoints DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION imbuetime_fail();").execute(&h.pool).await?;
    owner.clock_origin -= Duration::from_secs(2);
    let before = budget(h, 70).await?;
    let failure_debit = {
        // The first failure settles through the failed write before suspending
        // the retained occurrence. Keep that write from accruing a fresh debit.
        let freeze_started = std::time::Instant::now();
        let _clock = owner.freeze_owner_clock_for_test();
        let freeze_finished = std::time::Instant::now();
        assert!(
            !owner
                .checkpoint_timed_equipment(actor, admitted.game_session_id, true)
                .await
        );
        // The 2s clock advance plus the real time since the settled sample, and
        // one millisecond each for its remainder and for truncation.
        let min_ms = 2_000 + i64::try_from((freeze_started - settle_finished).as_millis())?;
        let max_ms = 2_002 + i64::try_from((freeze_finished - settle_started).as_millis())?;
        min_ms..=max_ms
    };
    assert_eq!(budget(h, 70).await?, before, "failed commit rolls back");
    {
        let pending = owner
            .states
            .timed_items
            .imbuement_clocks()
            .get(&admitted.game_session_id)
            .and_then(|clock| clock.pending.clone())
            .ok_or("retained checkpoint")?;
        assert_eq!(pending.changes.len(), 1);
        assert_eq!(
            sqlx::types::Uuid::parse_str(&pending.changes[0].item)?.into_bytes(),
            id(70),
            "only the Featherweight backpack ticks outside combat"
        );

        use crate::content::ReferenceResistanceKind as Kind;
        let effects = owner
            .read_admission_effects(admitted.game_session_id)
            .await
            .map_err(|_| "suspended effects")?
            .ok_or("effects")?;
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states
            .get(&runtime, actor, admitted.game_session_id)
            .ok_or("suspended state")?;
        assert_eq!(
            (
                state
                    .owned_skill_adjustments(owner.owner_now().get())
                    .map_err(debug)?
                    .adjust_skill(10, 2),
                effects.0.imbuement_skills[2],
                state
                    .equipped_element_protection(Kind::Earth)
                    .map(|p| p.numerator),
                effects.0.protections.get(&Kind::Earth).map(|p| p.numerator),
            ),
            (Some(14), 4, Some(15), Some(15)),
            "the failed tick and equipment reader both retain the sword's paused lifetimes"
        );
    }
    let suspended = capacity_frame(owner, admitted).await?;
    let pickup = move_ingot(owner, 111, LoopTarget::MainBackpack).await;
    assert_eq!(
        (suspended, pickup),
        (
            InventoryCapacity {
                capacity: base.capacity,
                free
            },
            LoopMoveResult::Refused(LoopMoveRefusal::Overweight)
        ),
        "a suspended lifetime must be excluded from both capacity callers",
    );
    // Sample an idle interval while the receipt is pending, then start combat with a hit.
    owner.clock_origin -= Duration::from_secs(10);
    assert!(
        !owner
            .checkpoint_timed_equipment(actor, admitted.game_session_id, true)
            .await
    );
    assert_eq!(budget(h, 71).await?, Some(1000), "idle recovery is free");
    let combat_started = std::time::Instant::now();
    enter_combat(owner, admitted, actor).await;
    let combat_sampled = std::time::Instant::now();
    owner.clock_origin -= Duration::from_millis(200);
    assert!(
        !owner
            .checkpoint_timed_equipment(actor, admitted.game_session_id, true)
            .await
    );
    assert_eq!(
        budget(h, 71).await?,
        Some(1000),
        "combat debit waits for replay"
    );
    owner.clock_origin -= Duration::from_millis(200);
    let recovery_started = std::time::Instant::now();
    // Apply the combat advance before freezing. The commit without an
    // acknowledgement and its replay now share the same owner time.
    let clock = owner.freeze_owner_clock_for_test();
    let recovery_sampled = std::time::Instant::now();
    sqlx::raw_sql("DROP TRIGGER imbuetime_fail ON game_item_imbuement_checkpoints; DROP FUNCTION imbuetime_fail();").execute(&h.pool).await?;
    // Commit the retained request without letting the owner observe its acknowledgement.
    let retained = owner
        .states
        .timed_items
        .imbuement_clocks()
        .get(&admitted.game_session_id)
        .and_then(|clock| clock.pending.clone())
        .ok_or("retained checkpoint")?;
    let current = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("current")?;
    owner
        .root
        .checkpoint_imbuements(owner.character, owner.holder, current, retained)
        .await
        .map_err(debug)?;
    let committed = budget(h, 70).await?;
    assert_eq!(
        owner.observe_inventory_capacity(admitted).await,
        Some(suspended)
    );
    assert!(
        owner
            .checkpoint_timed_equipment(actor, admitted.game_session_id, true)
            .await
    );
    drop(clock);
    assert_eq!(
        budget(h, 70).await?,
        committed,
        "lost acknowledgement replays without a second debit"
    );
    let snake_skin = budget(h, 71).await?.ok_or("Snake Skin still worn")?;
    // Bound the interval from the combat hit to the frozen replay sample.
    // Include the two 200ms clock advances and one millisecond for truncation.
    let min_ms = 400 + i64::try_from((recovery_started - combat_sampled).as_millis())?;
    let max_ms = 401 + i64::try_from((recovery_sampled - combat_started).as_millis())?;
    let charged_ms = 1000 - snake_skin;
    assert!(
        (min_ms..=max_ms).contains(&charged_ms),
        "Snake Skin must be charged {min_ms}..={max_ms}ms once, got {charged_ms}ms"
    );
    let charges: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_imbuement_checkpoints c
         CROSS JOIN LATERAL jsonb_array_elements(c.changes) change
         JOIN game_item_imbuements b ON b.applying_occurrence_id::text = change->>'occurrence'
         WHERE b.item_instance_id=encode($1,'hex')::uuid AND b.slot=0",
    )
    .bind(id(71).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(charges, 1, "recovery records one Snake Skin debit");
    let recovered = budget(h, 70).await?.ok_or("recovered")?;
    assert!(
        failure_debit.contains(&(before.ok_or("before")? - recovered)),
        "failure interval is paused"
    );
    assert_eq!(
        owner.observe_inventory_capacity(admitted).await,
        Some(active)
    );
    assert_eq!(
        move_ingot(owner, 112, LoopTarget::MainBackpack).await,
        LoopMoveResult::Committed
    );
    owner.clock_origin -= Duration::from_secs(2);
    owner.tick_timed_items().await;
    assert_eq!(budget(h, 71).await?, None, "expiry frees the occupied slot");
    let count:i64=sqlx::query_scalar("SELECT count(*) FROM game_item_imbuement_checkpoints WHERE changes @> '[{\"after_ms\":0}]'::jsonb").fetch_one(&h.pool).await?;
    assert_eq!(count, 1, "one immutable expiry audit");
    {
        use crate::content::ReferenceResistanceKind as Kind;
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states
            .get(&runtime, actor, admitted.game_session_id)
            .ok_or("expired state")?;
        assert_eq!(state.equipped_element_protection(Kind::Earth), None);
        assert_eq!(
            state
                .owned_skill_adjustments(owner.owner_now().get())
                .map_err(debug)?
                .adjust_skill(10, 2),
            Some(10),
            "an expired Slash no longer contributes"
        );
    }
    // A receipt replay after expiry is identical; a changed request under its key fails closed.
    let (transaction,changes):(String,serde_json::Value)=sqlx::query_as("SELECT transaction_id::text,changes FROM game_item_imbuement_checkpoints WHERE changes @> '[{\"after_ms\":0}]'::jsonb").fetch_one(&h.pool).await?;
    let hex = transaction.replace('-', "");
    let mut transaction_id = [0; 16];
    for (i, b) in transaction_id.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)?;
    }
    let mut request = crate::durability::imbuement::ImbuementCheckpoint {
        transaction_id,
        changes: serde_json::from_value(changes)?,
    };
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("current")?;
    owner
        .root
        .checkpoint_imbuements(owner.character, owner.holder, fence, request.clone())
        .await
        .map_err(debug)?;
    let mut stale_lifetime = request.clone();
    stale_lifetime.transaction_id = id(210);
    stale_lifetime.changes.retain(|d| d.after_ms == 0);
    assert!(
        owner
            .root
            .checkpoint_imbuements(owner.character, owner.holder, fence, stale_lifetime)
            .await
            .is_err(),
        "an old lifetime cannot be debited again under a fresh receipt"
    );
    let mut oversized = request.clone();
    oversized.transaction_id = id(211);
    oversized.changes = vec![oversized.changes[0].clone(); 31];
    assert!(
        owner
            .root
            .checkpoint_imbuements(owner.character, owner.holder, fence, oversized)
            .await
            .is_err(),
        "the 31st row is outside the checkpoint bound"
    );
    request.changes[0].after_ms += 1;
    assert!(
        owner
            .root
            .checkpoint_imbuements(owner.character, owner.holder, fence, request)
            .await
            .is_err()
    );
    // Unequip through the production handler, then inspect the now-empty slot over the wire.
    equip(owner, admitted, actor, 101, false).await?;
    let (_, _, reply) = exchange(
        owner,
        sword_ref,
        admitted,
        2,
        Some(ImbuementAction::Query),
        true,
    )
    .await?;
    assert!(
        reply
            .and_then(|r| r.window)
            .ok_or("window")?
            .applied
            .is_empty()
    );
    assert!(
        owner
            .stop_timed_actor(actor, admitted.game_session_id)
            .await
    );
    let saved = budget(h, 70).await?;
    owner.clock_origin -= Duration::from_secs(3600);
    // Reconstruct the volatile clock as after logout/restart. The first sample is a baseline,
    // never elapsed offline wall time; the durable remainder is the only source of truth.
    owner.states.timed_items.imbuement_clocks().clear();
    assert!(
        owner
            .checkpoint_timed_equipment(actor, admitted.game_session_id, true)
            .await
    );
    assert_eq!(
        budget(h, 70).await?,
        saved,
        "offline/restart time is paused"
    );
    let seal = h.recovery.seal_current().map_err(debug)?;
    let reopened = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let reloaded = h
        .root
        .read_worn_imbuements(&reopened, owner.holder, fence)
        .await
        .map_err(debug)?;
    assert_eq!(
        reloaded
            .iter()
            .find(|b| b.item == id(70))
            .map(|b| i64::from(b.remaining_ms)),
        saved
    );
    drop(reopened);
    drop(seal);
    let mut stale = fence;
    stale.character_lease_generation += 1;
    assert!(
        owner
            .root
            .read_worn_imbuements(owner.character, owner.holder, stale)
            .await
            .is_err()
    );
    Ok(())
}
