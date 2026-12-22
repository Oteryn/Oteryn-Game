use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::{Dependencies, TestResult};
use crate::foundation::{ChannelContentPin, ChannelId, WorldId};
use crate::gameplay_transport::connection::{FirstEntryOutcome, UseCommand};
use crate::gameplay_transport::equipment_move::move_equipment;
use crate::gameplay_transport::item_move::{EquipmentMove, EquipmentMoveResult};
use crate::gameplay_transport::item_view::ItemKey;
use crate::map::boot::tests::{floor_items, floor_pins, teleport_bundle};
use oteryn_protocol_oteryn::item_view::EquipmentSlot;
use std::time::Duration;

#[test]
fn timed_worn_rings_delayed_placement_preserves_new_wear_postgres() -> TestResult {
    scenario("delayed_placement_preserves_new_wear", false)
}

#[test]
fn timed_worn_rings_temple_relocation_settles_outgoing_wear_postgres() -> TestResult {
    scenario("temple_relocation_settles_outgoing_wear", true)
}

fn scenario(name: &'static str, relocate: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async move |admin| {
            let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
            let result = exercise(&h, relocate).await;
            let cleanup = h.cleanup().await;
            result.and(cleanup)
        })
    })
}

async fn exercise(h: &Harness, relocate: bool) -> TestResult {
    let recovery = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("active generation")?;
    let index = active
        .native_gameplay()
        .ok_or("native gameplay")?
        .item_index()
        .ok_or("item index")?;
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let (map_bytes, map_pins) = teleport_bundle();
    let map = crate::map::boot::boot(
        &map_bytes,
        &floor_pins(map_pins),
        world,
        channel,
        floor_items,
    )
    .map_err(debug)?;
    let cells = map
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = map.frame_binding_digest(world);
    let deps = Dependencies::with_content(
        ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            frame,
            map.map_revision_digest(),
            (6, 1, 8),
        ),
        pin.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    owner.evidence = &recovery.evidence;
    deps.bind_current_lease(&owner).await?;
    let actor = deps.actor;
    let session = deps.admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "fence")?
        .ok_or("current fence")?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence.item_fence());
    owner.states.command_ingress.admit(session);

    let base_key = "oteryn:item.tibia.i3052";
    let base_revision = index.revision(base_key).ok_or("Life Ring revision")?;
    let backpack_key = "oteryn:item.tibia.i2854";
    seed_custody(
        h,
        [
            (
                70,
                backpack_key,
                index.revision(backpack_key).ok_or("backpack revision")?,
            ),
            (90, base_key, base_revision),
        ],
    )
    .await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(active.identity().server_artifact_digest().as_slice())
        .bind(active.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;

    deps.initialize(&owner).await;
    {
        let mut runtime = owner.runtime.lock().await;
        assert_eq!(
            crate::gameplay_transport::actor_spell::qualified_protection_zone(
                &mut runtime,
                owner.movement_cells(),
                actor,
            ),
            Some(false),
        );
        let mut states = owner.states.spell_states.lock().await;
        states
            .get_mut(&runtime, actor, session)
            .ok_or("actor spell state")?
            .restore_saved_vitals(25, 0);
    }
    let item = ItemKey::Instance(id(90));
    let command = |admitted: super::AdmittedSession, command_id| UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: admitted.item_fence,
    };
    let equip = EquipmentMove::Equip {
        item,
        to: EquipmentSlot::Ring,
    };
    let unequip = EquipmentMove::Unequip {
        item,
        from: EquipmentSlot::Ring,
    };
    assert_eq!(
        move_equipment(&owner, actor, command(admitted, 1), equip).await,
        EquipmentMoveResult::Committed,
    );
    if relocate {
        owner.clock_origin -= Duration::from_secs(7);
        {
            let mut runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let mut destination = runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position();
            destination.x -= 1;
            assert!(
                crate::gameplay_transport::item_use::temple_scroll::temple_landing(
                    &mut runtime,
                    &mut states,
                    owner.movement_cells(),
                    actor,
                    session,
                    destination,
                    &crate::map::floor::BundleDoors(map.facts()),
                    owner.owner_now(),
                    true,
                )
            );
            assert_eq!(
                crate::gameplay_transport::actor_spell::qualified_protection_zone(
                    &mut runtime,
                    owner.movement_cells(),
                    actor,
                ),
                Some(true),
            );
        }
        owner.tick_timed_items().await;
        assert_eq!(
            {
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                states
                    .get(&runtime, actor, session)
                    .ok_or("player")?
                    .vitals()
                    .health
            },
            27,
            "credit the pulse earned outside protection"
        );
    } else {
        let full_ms: i64 = sqlx::query_scalar(
            "SELECT remaining_ms FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid",
        ).bind(id(90).as_slice()).fetch_one(&h.pool).await?;
        owner.clock_origin -= Duration::from_millis(u64::try_from(full_ms - 500)?);
        assert_eq!(
            move_equipment(&owner, actor, command(admitted, 2), unequip).await,
            EquipmentMoveResult::Committed
        );
        sqlx::raw_sql(
            "CREATE FUNCTION delay_ring_placement() RETURNS trigger LANGUAGE plpgsql AS $$
                 BEGIN PERFORM pg_sleep(0.75); RETURN NEW; END $$;
                 CREATE TRIGGER delay_ring_placement AFTER INSERT ON game_character_equipment_slots
                 FOR EACH ROW EXECUTE FUNCTION delay_ring_placement();",
        )
        .execute(&h.pool)
        .await?;
        assert_eq!(
            move_equipment(&owner, actor, command(admitted, 3), equip).await,
            EquipmentMoveResult::Committed
        );
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states
            .get(&runtime, actor, session)
            .ok_or("reworn ring state")?;
        assert!(
            state
                .equipped_remaining_ms(&id(90), owner.owner_now().get())
                .is_some_and(|ms| ms > 0),
            "placement latency cannot spend wear",
        );
    }
    Ok(())
}

async fn seed_custody(h: &Harness, seeded: [(u8, &str, &str); 2]) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (seed, key, revision) in seeded {
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,$4,1,1,encode($5,'hex')::uuid)")
            .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(key).bind(revision).bind(id(seed + 1).as_slice()).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).execute(&mut *tx).await?;
    for (ordinal, seed) in [(1, 90)] {
        sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,encode($6,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(ordinal).bind(id(seed + 2).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}
