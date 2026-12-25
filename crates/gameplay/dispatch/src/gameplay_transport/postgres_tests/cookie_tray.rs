//! Cake dough 6276 on a cookie tray 3464 gives tray 8020, with either operand in a nested bag.
use super::fixture::{Harness, debug, id, run};
use super::rust_lottery_fixtures::exchange;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use std::num::NonZeroU64;

const DOUGH: &str = "oteryn:item.tibia.i6276";
const TRAY: &str = "oteryn:item.tibia.i3464";
const FILLED: &str = "oteryn:item.tibia.i8020";
const BAG: &str = "oteryn:item.tibia.i2854";

#[derive(Clone, Copy)]
struct Nested {
    dough: bool,
    tray: bool,
}

#[test]
fn cookie_tray_fills_in_a_full_backpack() -> TestResult {
    run_case(Nested { dough: false, tray: false })
}

#[test]
fn cookie_tray_takes_dough_from_a_nested_bag() -> TestResult {
    run_case(Nested { dough: true, tray: false })
}

#[test]
fn cookie_tray_keeps_its_place_in_a_nested_bag() -> TestResult {
    run_case(Nested { dough: false, tray: true })
}

#[test]
fn cookie_tray_fills_with_both_operands_nested() -> TestResult {
    run_case(Nested { dough: true, tray: true })
}

fn run_case(nested: Nested) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || {
            run(async move |admin| {
                let harness =
                    Harness::create_with_admission_seed(admin, "cookie_tray", true, false).await?;
                let result = exercise(&harness, nested).await;
                harness.cleanup().await?;
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "cookie tray case panicked")??;
    eprintln!(
        "POSTGRES_CASE_COMPLETED cookie_tray dough={} tray={}",
        nested.dough, nested.tray
    );
    Ok(())
}

async fn exercise(harness: &Harness, nested: Nested) -> TestResult {
    super::reset();
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native item content")?;
    let index = native.item_index().ok_or("item index")?;
    let oven = "oteryn:item.tibia.i2535";
    let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
    let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
        (BAG, reference(BAG).ok_or("bag definition")?.get() - 1),
        (oven, reference(oven).ok_or("oven definition")?.get() - 1),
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
        world,
        channel,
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
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
    admitted.item_fence = Some(fence);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    deps.bind_lease(fence).await?;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 12, 14, 15, 18])
            .ok_or("carried USE and container capabilities")?;

    // 71 is the dough, 72 the tray and 73 the inner bag. The backpack has 20 places.
    let mut entries = vec![(DOUGH, 2), (TRAY, 1), (BAG, 1)];
    let in_bag = nested.dough || nested.tray;
    if !in_bag {
        entries.resize(20, ("oteryn:item.tibia.i3031", 1));
    }
    super::item_look_fixtures::seed_main_backpack(harness, &entries).await?;
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (item, ordinal, moved) in [(71, 1_i64, nested.dough), (72, 2, nested.tray)] {
        if moved {
            sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(item).as_slice()).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,game_character_uuid_v7())")
                .bind(id(item).as_slice()).bind(id(42).as_slice()).bind(id(73).as_slice()).bind(ordinal)
                .execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;

    // The wire fixture replaces both handles by the ones that the server published. With a
    // nested operand it first opens the inner bag as the command before this one.
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(NonZeroU64::MIN)),
        use_with_position: None,
    })
    .map_err(debug)?;
    let command = admitted.continuity.next_command_id + u64::from(in_bag);
    let (_, result, sent) = exchange(
        &owner,
        admitted,
        command,
        &payload,
        reference(DOUGH),
        reference(TRAY),
    )
    .await?;
    assert_eq!(result, UseDisposition::Committed);
    assert_filled(harness, nested).await?;

    // A new owner answers the same command from its receipt and changes nothing.
    drop(owner);
    let mut restarted = deps.owner(harness, &authority);
    restarted.active_generation = Some(active);
    restarted.movement_cells = (&cells).into();
    deps.initialize(&restarted).await;
    if in_bag {
        // The new command directory knows no session yet, so command 1 must come first. The Guild
        // read is refused without its capability and changes nothing.
        if harness.root.has_ready_demand() {
            harness.root.maintain_ready_once().await.map_err(debug)?;
        }
        let first = admitted.continuity.next_command_id;
        let read = oteryn_protocol_oteryn::guild::encode_guild_query(
            &oteryn_protocol_oteryn::guild::GuildQuery::Own,
        )
        .map_err(debug)?;
        let (status, _) = super::guild_wire_fixtures::exchange(
            &restarted,
            &mut admitted,
            first,
            oteryn_protocol_oteryn::guild::COMMAND_TYPE_GUILD_QUERY,
            &read,
        )
        .await?;
        assert_eq!(status, oteryn_protocol_oteryn::CommandStatus::Rejected);
    }
    assert_eq!(admitted.continuity.next_command_id, command);
    let (_, replayed, _) = exchange(&restarted, admitted, command, &sent, None, None).await?;
    assert_eq!(replayed, UseDisposition::Committed);
    assert_filled(harness, nested).await
}

async fn assert_filled(harness: &Harness, nested: Nested) -> TestResult {
    let inputs: Vec<(i64, i16)> = sqlx::query_as(
        "SELECT quantity,lifecycle FROM game_item_instances
         WHERE definition_production_key IN ($1,$2) ORDER BY definition_production_key DESC",
    )
    .bind(DOUGH)
    .bind(TRAY)
    .fetch_all(&harness.pool)
    .await?;
    assert_eq!(inputs, [(1, 1), (0, 2)], "one dough and the tray are used");

    let filled: Vec<(String, i64, Vec<u8>, String)> = sqlx::query_as(
        "SELECT i.item_instance_id::text,i.quantity,decode(replace(p.parent::text,'-',''),'hex'),p.ordinal
         FROM game_item_instances i JOIN (
             SELECT item_instance_id,parent_item_instance_id AS parent,placement_ordinal::text AS ordinal
               FROM game_item_container_entries
             UNION ALL
             SELECT item_instance_id,parent_item_instance_id,placement_ordinal::text
               FROM game_item_nested_entries
         ) p USING(item_instance_id)
         WHERE i.definition_production_key=$1 AND i.lifecycle=1",
    )
    .bind(FILLED)
    .fetch_all(&harness.pool)
    .await?;
    let [(_, quantity, parent, ordinal)] = filled.as_slice() else {
        return Err(format!("expected one placed filled tray, found {}", filled.len()).into());
    };
    assert_eq!(*quantity, 1);
    let bag = if nested.tray { 73 } else { 70 };
    assert_eq!(parent.as_slice(), id(bag).as_slice());
    if nested.tray {
        assert_eq!(ordinal, "2", "the filled tray keeps the empty tray's place");
    }

    let (recipe, dough_nested, tray_nested, audited): (String, bool, bool, bool) = sqlx::query_as(
        "SELECT r.recipe,r.event_source_location IS NOT NULL,r.ingredient_location IS NOT NULL,
                r.envelope_sha256=a.envelope_sha256 AND a.envelope_sha256=sha256(a.envelope)
         FROM game_item_craft_records r JOIN game_item_audit_outbox a USING(event_id)",
    )
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(recipe, "oteryn:item-conversion.fill-cookie-tray");
    assert_eq!((dough_nested, tray_nested), (nested.dough, nested.tray));
    assert!(audited);
    let records: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_craft_records")
        .fetch_one(&harness.pool)
        .await?;
    assert_eq!(records, 1);
    Ok(())
}
