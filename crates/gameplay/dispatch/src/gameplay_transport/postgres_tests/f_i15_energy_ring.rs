use super::{
    Dependencies, TestResult,
    death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin},
    e2e_eqp_wire::{
        self as wire, disconnected, read_inventory_snapshot, read_result, send_command,
    },
    fixture::{Harness, debug, id},
    house_transfer_fixtures::{RecoverySource, prepare_owned_session},
    item_look_fixtures::seed_main_backpack,
    kill_reward_e2e_fixtures::scenario_thread,
    maintain_ready, prepare_current_session,
};
use crate::ability::creature_bite::CreatureBiteVitals;
use crate::foundation::{WorldId, owner_timer::SemanticTimeMicros};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{AdmittedSession, FirstEntryOutcome, IDLE_LIVENESS, serve_admitted},
};
use oteryn_protocol_oteryn::{CommandStatus, item_view::*};
use tokio::io::AsyncWriteExt;

#[test]
fn invalid_energy_ring_moves_preserve_custody_and_leave_shield_inactive() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| exercise(admin, Case::Refusals).await)?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED invalid_energy_ring_moves_preserve_custody_and_leave_shield_inactive"
    );
    Ok(())
}

#[test]
fn energy_ring_combat_respects_odd_mana_spell_shield_precedence_and_bypass() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| exercise(admin, Case::Combat).await)?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED energy_ring_combat_respects_odd_mana_spell_shield_precedence_and_bypass"
    );
    Ok(())
}

#[test]
fn energy_ring_equip_ack_loss_replays_once_and_expiry_rejects_the_old_fence() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| exercise(admin, Case::Resume).await)?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED energy_ring_equip_ack_loss_replays_once_and_expiry_rejects_the_old_fence"
    );
    Ok(())
}

#[test]
fn occupied_ring_slot_with_an_unhosted_deadline_refuses_energy_ring_swap() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| exercise(admin, Case::Occupied).await)?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED occupied_ring_slot_with_an_unhosted_deadline_refuses_energy_ring_swap"
    );
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Refusals,
    Combat,
    Resume,
    Occupied,
}

async fn exercise(admin: String, case: Case) -> TestResult {
    let compatible = case != Case::Refusals;
    let h = Harness::create_with_admission_seed(admin, "i15_refusals", true, false).await?;
    if case == Case::Resume {
        prepare_owned_session(&h).await?;
    } else {
        prepare_current_session(&h).await?;
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = {
        let _boot = h
            .root
            .boot_pass_deadline(std::time::Duration::from_secs(15));
        h.root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?
    };
    let recovery = if case == Case::Resume {
        Some(RecoverySource::start(&h).await?)
    } else {
        None
    };
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("active generation")?;
    let index = active
        .native_gameplay()
        .and_then(|native| native.item_index())
        .ok_or("item index")?;
    let ring = "oteryn:item.tibia.i3051";
    let definition = index
        .definition_ref("Item", ring, "definition-r1")
        .ok_or("Energy Ring definition")?;
    let frame = pin.frame_binding().digest();
    let room = pin.qualified_room().clone();
    let deps = Dependencies::with_content(
        pin.into_channel_pin(),
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(active);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    let session = deps.admitted.game_session_id;
    {
        let runtime = owner.runtime.lock().await;
        owner
            .states
            .spell_states
            .lock()
            .await
            .initialize(
                &runtime,
                deps.actor,
                session,
                crate::spell::cast::CharacterCastFacts {
                    vocation: if compatible {
                        crate::spell::Vocation::Knight
                    } else {
                        crate::spell::Vocation::Sorcerer
                    },
                    level: 50,
                    magic_level: 10,
                    max_health: 1_000,
                    max_mana: 102,
                    max_soul: 100,
                },
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("initialize spell state")?;
    }
    let (current, _) =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?;
    deps.runtime
        .lock()
        .await
        .bind_attacker_lease(deps.actor, session, current.current_character_lease())
        .map_err(debug)?;
    let mut admitted = deps.admitted;
    admitted.item_fence = Some(current_fence(&owner, session).await?.item_fence());
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 12])
            .ok_or("equip selection")?;

    let entries: &[_] = match case {
        Case::Resume => &[(ring, 1), (ring, 1)],
        Case::Occupied => &[(ring, 1), ("oteryn:item.tibia.i907", 1)],
        Case::Combat | Case::Refusals => &[(ring, 1)],
    };
    seed_main_backpack(&h, entries).await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_build_state(character_id,vocation,magic_level,mana_spent,fist_level,fist_tries,club_level,club_tries,sword_level,sword_tries,axe_level,axe_tries,distance_level,distance_tries,shielding_level,shielding_tries,fishing_level,fishing_tries,committed_character_revision,last_build_occurrence_id) VALUES(encode($1,'hex')::uuid,$2,10,0,10,0,10,0,10,0,10,0,10,0,10,0,10,0,2,encode($3,'hex')::uuid) ON CONFLICT(character_id) DO UPDATE SET vocation=EXCLUDED.vocation")
        .bind(id(41).as_slice()).bind(if compatible { "knight" } else { "sorcerer" })
        .bind(id(30).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&mut *tx).await?;
    if case == Case::Occupied {
        // A legacy shapeshifter ring has custody in the ring slot but no owner for its deadline.
        // This occupied slot cannot participate in the ordinary atomic swap.
        let placed: Option<i16> = sqlx::query_scalar(
            "WITH displaced AS (
                DELETE FROM game_item_container_entries WHERE item_instance_id=$1
                RETURNING character_id,item_instance_id,world_id,placed_transaction_id
             )
             INSERT INTO game_character_equipment_slots
                 (character_id,slot,item_instance_id,world_id,placed_transaction_id)
             SELECT character_id,8,item_instance_id,world_id,placed_transaction_id FROM displaced
             RETURNING slot",
        )
        .bind(sqlx::types::Uuid::from_bytes(id(72)))
        .fetch_optional(&mut *tx)
        .await?;
        assert_eq!(placed, Some(8));
    }
    tx.commit().await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(active.identity().server_artifact_digest().as_slice())
        .bind(active.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;

    if case == Case::Resume {
        admitted.continuity.selected_capabilities = wire::select_capabilities()?;
        let worn = index
            .definition_ref("Item", "oteryn:item.tibia.i3088", "definition-r1")
            .ok_or("equipped Energy Ring definition")?;
        resume_equip(&h, owner, admitted, definition, worn).await?;
    } else {
        combat_or_refusals(&h, &owner, admitted, definition, case).await?;
    }
    drop(recovery);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn combat_or_refusals(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    definition: std::num::NonZeroU32,
    case: Case,
) -> TestResult {
    let equip = case == Case::Combat;
    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
    let session = admitted.game_session_id;
    let generation = admitted.continuity.connection_generation;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        disconnected(end, "I15 refusal stream")
    };
    let driving = async {
        let inventory = read_inventory_snapshot(&mut client, generation).await?;
        let energy = inventory
            .entries
            .iter()
            .find(|item| item.item_definition_ref == definition)
            .ok_or("Energy Ring handle")?;
        let stale = ItemHandle::new(u64::MAX).ok_or("stale handle")?;
        let refusals = [
            (
                energy.handle,
                EquipmentSlot::RightHand,
                ItemMoveOutcome::SlotMismatch,
            ),
            (stale, EquipmentSlot::Ring, ItemMoveOutcome::Stale),
            (
                energy.handle,
                EquipmentSlot::Ring,
                ItemMoveOutcome::RequirementNotMet,
            ),
        ];
        let accepted = [(energy.handle, EquipmentSlot::Ring, ItemMoveOutcome::Moved)];
        let blocked = [(
            energy.handle,
            EquipmentSlot::Ring,
            ItemMoveOutcome::NotSupported,
        )];
        let moves: &[_] = match case {
            Case::Occupied => {
                let [occupant] = inventory.equipment.as_slice() else {
                    return Err("expected the occupied ring slot in the wire snapshot".into());
                };
                assert_eq!(occupant.slot, EquipmentSlot::Ring);
                assert_ne!(occupant.item.item_definition_ref, definition);
                &blocked
            }
            Case::Combat => &accepted,
            Case::Refusals => &refusals,
            Case::Resume => return Err("resume uses its own wire exercise".into()),
        };
        for (offset, &(source, slot, expected)) in moves.iter().enumerate() {
            let ordinal = admitted.continuity.next_command_id + u64::try_from(offset)?;
            let payload = encode_item_move_intent_for(
                &ItemMoveIntent {
                    source,
                    destination: ItemMoveDestination::Equipment(slot),
                },
                ItemMoveSelection {
                    equip_drop: true,
                    ..Default::default()
                },
            )
            .map_err(debug)?;
            send_command(
                &mut client,
                generation,
                ordinal,
                COMMAND_TYPE_ITEM_MOVE_INTENT,
                &payload,
            )
            .await?;
            let reply =
                read_result(&mut client, generation, ordinal, CommandStatus::Accepted).await?;
            assert_eq!(
                decode_item_move_result_with_equip_drop(&reply, true).map_err(debug)?,
                expected,
                "item move {ordinal}"
            );
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        tokio::try_join!(serving, driving)
    })
    .await??;

    let (carried, worn, timed, receipts): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=$1),
                (SELECT count(*) FROM game_character_equipment_slots WHERE item_instance_id=$1),
                (SELECT count(*) FROM game_item_timed_states WHERE item_instance_id=$1),
                (SELECT count(*) FROM game_character_equipment_receipts WHERE item_instance_id=$1)",
    )
    .bind(sqlx::types::Uuid::from_bytes(id(71)))
    .fetch_one(&h.pool)
    .await?;
    // The settling checkpoint of an equip stores the time worn since the committed placement.
    let custody = if equip { (0, 1, 1, 1) } else { (1, 0, 0, 0) };
    assert_eq!((carried, worn, timed, receipts), custody);
    let clock_started = owner
        .states
        .timed_items
        .sessions
        .lock()
        .await
        .get(&session)
        .is_some_and(|clock| clock.items.contains_key(&id(71)));
    assert_eq!(clock_started, equip);
    if case == Case::Occupied {
        let still_worn: sqlx::types::Uuid = sqlx::query_scalar(
            "SELECT item_instance_id FROM game_character_equipment_slots WHERE character_id=$1 AND slot=8",
        ).bind(sqlx::types::Uuid::from_bytes(id(41))).fetch_one(&h.pool).await?;
        assert_eq!(still_worn, sqlx::types::Uuid::from_bytes(id(72)));
    }

    {
        use crate::player_lethal::PlayerHitKind;
        use crate::spell::{actor_conditions::apply_combat_change, combat_batch::*};
        use oteryn_protocol_oteryn::analyser::AnalyserDamageSource;

        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let now = SemanticTimeMicros::from_micros(owner.owner_now().get());
        // TibiaWiki, https://tibia.fandom.com/wiki/Energy_Ring (15.25: 2 mana per damage).
        // Crystal 201189f8 src/game/game.cpp:8142 excludes Undefined damage from mana shield.
        let shielded = [
            (PlayerHitKind::Physical, 5, (1000, 92)),
            (PlayerHitKind::Physical, 5, (998, 89)),
            (PlayerHitKind::Undefined, 5, (993, 89)),
            (PlayerHitKind::Physical, 45, (992, 1)),
            (PlayerHitKind::Physical, 1, (991, 1)),
        ];
        let unshielded = [(PlayerHitKind::Physical, 5, (995, 102))];
        let hits: &[_] = if equip { &shielded } else { &unshielded };
        for (step, &(kind, damage, expected)) in hits.iter().enumerate() {
            if equip && step == 1 {
                // Seed a finite spell shield so the next hit exhausts it and spills to HP.
                let state = states
                    .get_mut(&runtime, actor, session)
                    .ok_or("spell state")?;
                apply_combat_change(
                    state,
                    &OwnerCombatChange::ManaShield(ManaShieldState {
                        capacity: 3,
                        expires_ms: now.get() / 1_000 + 60_000,
                    }),
                    now.get() / 1_000,
                )
                .map_err(debug)?;
            }

            states
                .apply_creature_damage_kind(
                    &runtime,
                    actor,
                    session,
                    damage,
                    kind,
                    now,
                    AnalyserDamageSource::Creature(None),
                )
                .ok_or("creature hit")?;
            let vitals = states
                .get(&runtime, actor, session)
                .ok_or("after hit")?
                .vitals();
            assert_eq!(
                (vitals.health, vitals.mana),
                expected,
                "{kind:?} hit for {damage}"
            );
        }
    }

    Ok(())
}

async fn resume_equip(
    h: &Harness,
    mut owner: ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    definition: std::num::NonZeroU32,
    worn: std::num::NonZeroU32,
) -> TestResult {
    use crate::durability::character_equipment::{
        EquipmentMoveRefusal, with_lost_equipment_move_ack,
    };
    use crate::gameplay_transport::{
        connection::{FreshAdmissionAuthority, UseCommand},
        item_move::{EquipmentMove, EquipmentMoveResult},
        item_view::ItemKey,
    };
    use std::time::Duration;

    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
    let session = admitted.game_session_id;
    let generation = admitted.continuity.connection_generation;
    let ordinal = admitted.continuity.next_command_id;
    let equip_started = std::time::Instant::now();
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let (end, lost_ack) = with_lost_equipment_move_ack(serve_admitted(
            &mut server,
            admitted,
            &owner,
            IDLE_LIVENESS,
        ))
        .await;
        drop(server);
        assert!(
            lost_ack,
            "equip committed before its acknowledgement was lost"
        );
        disconnected(end, "Energy Ring lost equip acknowledgement")
    };
    let driving = async {
        let inventory = read_inventory_snapshot(&mut client, generation).await?;
        let [first, second] = inventory.entries.as_slice() else {
            return Err("expected two carried rings".into());
        };
        assert_eq!(first.item_definition_ref, definition);
        assert_eq!(second.item_definition_ref, definition);
        let payload = encode_item_move_intent_for(
            &ItemMoveIntent {
                // Domain 9 lists the newest backpack placement first. Equip ordinal 1.
                source: second.handle,
                destination: ItemMoveDestination::Equipment(EquipmentSlot::Ring),
            },
            ItemMoveSelection {
                equip_drop: true,
                ..Default::default()
            },
        )
        .map_err(debug)?;
        send_command(
            &mut client,
            generation,
            ordinal,
            COMMAND_TYPE_ITEM_MOVE_INTENT,
            &payload,
        )
        .await?;
        wire::assert_no_result(&mut client, ordinal).await?;
        Ok::<_, Box<dyn std::error::Error>>(payload)
    };
    let (lost, payload) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serving, driving)
    })
    .await??;
    maintain_ready(owner.root).await?;
    let reference = wire::command_ref(lost, ordinal)?;
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(reference)
    );
    let committed = wire::durable(&h.pool, session).await?;
    assert_eq!(
        committed.placement,
        (0, 0, 1),
        "ordinal 1 is the equipped ring"
    );
    assert_eq!(committed.receipts, (1, 0));
    assert_eq!(committed.equipment_revision, 2);
    assert!(
        committed.timed[0].is_null(),
        "duration starts with its full lazy budget"
    );

    wire::publish_loss(&owner, lost).await?;
    let (successor, inventory, replay) = wire::signed_successor(
        &h.pool,
        &owner,
        lost,
        (72, &RecoverySource::token(72)?),
        &wire::Replay {
            ordinal,
            kind: COMMAND_TYPE_ITEM_MOVE_INTENT,
            payload: &payload,
            target: None,
        },
    )
    .await?;
    assert_eq!(
        decode_item_move_result(&replay).map_err(debug)?,
        ItemMoveOutcome::Moved
    );
    let [equipped] = inventory.equipment.as_slice() else {
        return Err("expected one equipped ring after resume".into());
    };
    assert_eq!(
        (equipped.slot, equipped.item.item_definition_ref),
        (EquipmentSlot::Ring, worn)
    );
    // Reconciling the retained equip first settles the time the ring was already worn.
    let resumed = wire::durable(&h.pool, session).await?;
    let settled = resumed.timed[0]["remaining_ms"]
        .as_i64()
        .ok_or("settled ring budget")?;
    let worn_since_equip = i64::try_from(equip_started.elapsed().as_millis())?;
    assert!((600_000 - worn_since_equip..600_000).contains(&settled));
    assert_eq!(resumed.timed[1].as_array().map(Vec::len), Some(1));
    assert_eq!(resumed.timed[1][0]["remaining_ms_after"], settled);
    assert_eq!(
        wire::Durable {
            timed: committed.timed.clone(),
            ..resumed
        },
        committed,
        "duplicate equip changes no other durable state"
    );

    assert!(
        owner
            .states
            .command_ingress
            .original_terminalized(reference)
    );
    assert_eq!(
        hit(&owner, admitted).await?,
        (1000, 92),
        "resumed ring shields the next hit"
    );
    let equipped_at = owner
        .states
        .timed_items
        .sessions
        .lock()
        .await
        .get(&session)
        .and_then(|clock| clock.items.get(&id(71)))
        .ok_or("resumed ring clock")?
        .at_ms;
    owner.clock_origin -= Duration::from_secs(60);
    let elapsed = || -> TestResult<i64> {
        Ok(i64::try_from(owner.clock_origin.elapsed().as_millis())? - i64::try_from(equipped_at)?)
    };
    let before_tick = elapsed()?;
    {
        let _lane = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("timed equipment lane")?;
        assert!(owner.checkpoint_timed_equipment(actor, session, true).await);
    }
    let budget = wire::durable(&h.pool, session).await?;
    let remaining = budget.timed[0]["remaining_ms"]
        .as_i64()
        .ok_or("running ring budget")?;
    // https://tibia.fandom.com/wiki/Energy_Ring specifies 10 minutes of worn time.
    assert!((settled - elapsed()?..=settled - before_tick).contains(&remaining));
    let advances = budget.timed[1].as_array().ok_or("advance receipts")?;
    assert_eq!(advances.len(), 2);
    assert_eq!(advances[1]["remaining_ms_after"], remaining);

    owner.clock_origin -= Duration::from_secs(600);
    for _ in 0..2 {
        let _lane = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("timed equipment lane")?;
        assert!(owner.checkpoint_timed_equipment(actor, session, true).await);
    }
    let retired = wire::durable(&h.pool, session).await?;
    let lifecycle: i16 =
        sqlx::query_scalar("SELECT lifecycle FROM game_item_instances WHERE item_instance_id=$1")
            .bind(sqlx::types::Uuid::from_bytes(id(71)))
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(lifecycle, 2);
    assert_eq!(retired.timed[1].as_array().map(Vec::len), Some(3));
    assert_eq!(retired.receipts, (1, 0));
    assert_eq!(retired.placement, (0, 0, 0));
    assert_eq!(retired.equipment_revision, budget.equipment_revision + 1);

    let stale = owner
        .move_equipment(
            actor,
            UseCommand {
                game_session_id: session,
                command_id: successor.continuity.next_command_id,
                item_fence: admitted.item_fence,
            },
            EquipmentMove::Equip {
                item: ItemKey::Instance(id(72)),
                to: EquipmentSlot::Ring,
            },
        )
        .await;
    assert_eq!(
        stale,
        EquipmentMoveResult::Refused(EquipmentMoveRefusal::Rejected)
    );
    assert_eq!(wire::durable(&h.pool, session).await?, retired);

    assert_eq!(
        hit(&owner, admitted).await?,
        (995, 92),
        "expiry and the old fence leave the shield inactive"
    );
    Ok(())
}

async fn hit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<(u32, u32)> {
    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
    let session = admitted.game_session_id;
    let mut runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    states
        .apply_creature_damage(
            &mut runtime,
            actor,
            session,
            5,
            SemanticTimeMicros::from_micros(owner.owner_now().get()),
        )
        .ok_or("creature hit")?;
    let vitals = states
        .get(&runtime, actor, session)
        .ok_or("vitals after hit")?
        .vitals();
    Ok((vitals.health, vitals.mana))
}
