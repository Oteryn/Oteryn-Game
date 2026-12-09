use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::foundation::ChannelContentPin;

const BACKPACK: &str = "oteryn:item.tibia.i2854";
const TEMPORARY: &str = "oteryn:item.tibia.i25719";
const GOLD: &str = "oteryn:item.tibia.i3031";
const PLATINUM: &str = "oteryn:item.tibia.i3035";

#[test]
fn targeted_converter_replies_committed_and_retires_on_its_last_charge() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "targeted converter PostgreSQL thread panicked")??;
    eprintln!(
        "POSTGRES_CASE_COMPLETED targeted_converter_replies_committed_and_retires_on_its_last_charge"
    );
    Ok(())
}

fn scenario() -> TestResult {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
    };
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "e03_targeted_depletion", true, false)
            .await?;
        let recovery_source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active")?;
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("item index")?;
        let definition = |key: &str| {
            index
                .definition_ref("Item", key, "definition-r1")
                .ok_or("item definition")
        };
        let (bytes, pins) = crate::map::boot::tests::bundle_with_item_ids(
            (BACKPACK, definition(BACKPACK)?.get() - 1),
            (PLATINUM, definition(PLATINUM)?.get() - 1),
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
            crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
            |key| {
                Some(crate::map::facts::ItemDefinition {
                    reference: definition(key).ok()?,
                    solid: Some(false),
                    blocks_projectile: false,
                    pickupable: true,
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let room = pin.qualified_room().clone();
        let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            pin.qualified_room().map_revision_digest(),
            (2, 0, 7),
        );
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &recovery_source.evidence;
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        super::item_look_fixtures::seed_main_backpack(&h, &[(TEMPORARY, 1), (GOLD, 100)]).await?;
        let mut seed = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *seed)
            .await?;
        sqlx::query("INSERT INTO game_item_timed_states(item_instance_id,charges,state_revision) VALUES(encode($1,'hex')::uuid,1,1)")
            .bind(id(71).as_slice()).execute(&mut *seed).await?;
        seed.commit().await?;
        deps.initialize(&owner).await;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING").bind(id(41).as_slice()).execute(&h.pool).await?;
        super::tutorial_vitals_fixture::publish_native_activation(&h, &pin).await?;
        let dummy = std::num::NonZeroU64::MIN;
        let targeted = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(dummy),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Item(dummy)),
            use_with_position: None,
        })
        .map_err(debug)?;
        let session = deps.admitted.game_session_id;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|_| "fence")?
            .ok_or("fence")?
            .item_fence();
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 12, 14, 15, 18, 171],
        )
        .ok_or("capabilities")?;
        let (_, disposition, _) = super::rust_lottery_fixtures::exchange(
            &owner,
            admitted,
            1,
            &targeted,
            Some(definition(TEMPORARY)?),
            Some(definition(GOLD)?),
        )
        .await?;
        assert_eq!(disposition, UseDisposition::Committed);

        // Tibia Wiki, Temporary Gold Converter: https://tibia.fandom.com/wiki/Temporary_Gold_Converter
        let carried: Vec<(String, i64)> = sqlx::query_as(
            "SELECT i.definition_production_key, i.quantity FROM game_item_container_entries e
             JOIN game_item_instances i USING(item_instance_id)
             WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1
             ORDER BY i.definition_production_key",
        )
        .bind(id(41).as_slice())
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(carried, [(PLATINUM.to_owned(), 1)]);
        let lifecycle: i16 = sqlx::query_scalar(
            "SELECT lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid",
        ).bind(id(71).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(lifecycle, 2);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
