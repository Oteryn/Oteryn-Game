use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{
    NativeEntryStart, ProjectV2AbilityEffect, ProjectV2AuthoringProfileData,
    ProjectV2InlineEffectOperation, creature_attack_geometry,
};
use crate::durability::creature_source_items::ScheduledCreatureSourceItems;
use crate::durability::native_world_items::SpellGroundTarget;
use crate::foundation::{ChannelContentPin, MovementLocalPosition};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

#[test]
fn warlock_field_cast_commits_only_present_tiles_and_replays_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("warlock-field-footprint", || {
        run(async |admin| {
            let harness =
                Harness::create_with_admission_seed(admin, "warlock_field_footprint", false, false)
                    .await?;
            let result = exercise(&harness).await;
            let cleanup = harness.cleanup().await;
            result?;
            cleanup?;
            eprintln!("POSTGRES_CASE_COMPLETED warlock_field_footprint");
            Ok(())
        })
    })
}

async fn exercise(harness: &Harness) -> TestResult {
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let original = Dependencies::new()?;
    let (controller, pin) = crate::content::native_gameplay::test_support::activated_loop_monster(
        original.admitted.world_id,
        false,
    );
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;

    // Keep three existing grass tiles in a row. Both vertical arms of the
    // Warlock's authored cross land on known absent bundle tiles.
    let (bytes, mut bundle_pin) = crate::map::boot::tests::bundle();
    let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
    bundle.manifest.palette.truncate(1);
    bundle.manifest.palette[0].key = "oteryn:terrain.tibia.i100".into();
    bundle.sectors[0].tiles.truncate(3);
    for tile in &mut bundle.sectors[0].tiles {
        tile.y += 1;
    }
    let [left, center, _] = bundle.sectors[0].tiles.as_slice() else {
        return Err("sparse bundle row".into());
    };
    let start = NativeEntryStart {
        x: i32::from(center.x),
        y: i32::from(center.y),
        floor: 7,
    };
    let caster_x = i32::from(left.x);
    let bytes =
        oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &bundle.spawns)
            .map_err(debug)?;
    bundle_pin.digest = oteryn_world_bundle::bundle::read(&bytes)
        .map_err(debug)?
        .digest;
    let base = crate::map::load(&bytes, &bundle_pin).map_err(debug)?;
    let world = crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: bundle_pin,
            start: crate::map::overlay::TilePos {
                x: start.x.try_into()?,
                y: start.y.try_into()?,
                floor: -7,
            },
        },
        original.admitted.world_id,
        original.admitted.channel_id,
        |_| None,
    )
    .map_err(debug)?;
    let entry = pin.qualified_room();
    let room = entry
        .bundle_view(
            world
                .movement_cells(entry.movement_cells())
                .map_err(debug)?,
            world.frame_binding_digest(original.admitted.world_id),
            world.map_revision_digest(),
            start,
        )
        .ok_or("bundle view")?;
    let channel_pin = ChannelContentPin::from_activation(
        original.admitted.world_id,
        pin.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content_and_capacity(channel_pin, room, original.spells, 4)?;
    let owner = deps.owner(harness, &authority);
    let permit = owner.optional_spell_lane_permit().await.ok_or("spell lane")?;
    let mut runtime = deps.runtime.lock().await;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let creature_key = "oteryn:creature.warlock";
    let health = u64::try_from(
        runtime
            .companion_policy(creature_key)
            .map_err(debug)?
            .maximum_health,
    )?;
    runtime
        .begin_activation_spawn_sources(vec![(
            vec![(
                (caster_x, start.y, -start.floor),
                60_000,
                creature_key.to_owned(),
                health,
                false,
            )],
            5_000,
        )])
        .map_err(debug)?;
    assert_eq!(
        runtime
            .realize_activation_spawn_window(0)
            .map_err(debug)?
            .realized,
        1
    );
    let issuer = runtime.spawn_point_creatures()[0].2.ok_or("live Warlock")?;
    let record = native
        .creature_profiles()
        .records
        .iter()
        .find(|record| record.profile.target.key == creature_key)
        .ok_or("Warlock profile")?;
    let ProjectV2AuthoringProfileData::Behavior(behavior) =
        &record.behavior.as_ref().ok_or("Warlock behavior")?.data
    else {
        return Err("Warlock behavior kind".into());
    };
    let (entry_index, entry, profile) = behavior
        .attacks
        .iter()
        .enumerate()
        .find_map(|(index, entry)| {
            native
                .source_item_ability(&record.profile.target, &entry.ability)
                .map(|profile| (index, entry, profile))
        })
        .ok_or("Warlock field schedule")?;
    let ProjectV2AuthoringProfileData::Ability(ability) = &profile.data else {
        return Err("Warlock ability kind".into());
    };
    let details = ability.details.as_ref().ok_or("Warlock field details")?;
    let [ProjectV2AbilityEffect::Inline(effect)] = details.effects.as_slice() else {
        return Err("Warlock field effect".into());
    };
    let ProjectV2InlineEffectOperation::CreateItem { item } = &effect.operation else {
        return Err("Warlock field item".into());
    };
    assert!(details.needs_target);
    let offsets = creature_attack_geometry::offsets(
        details.area.as_ref().ok_or("Warlock field area")?,
        creature_attack_geometry::Facing::East,
    )
    .map_err(debug)?;
    let target = runtime
        .read_actor_position(deps.actor)
        .map_err(debug)?
        .position();
    let mut expected = Vec::new();
    for &(dx, dy) in &offsets {
        if dy == 0 {
            expected.push(
                SpellGroundTarget::for_native_tile_read(
                    &deps.room,
                    &runtime,
                    MovementLocalPosition {
                        x: target.x + dx,
                        ..target
                    },
                )
                .map_err(debug)?
                .spatial_position,
            );
        }
    }
    assert!(expected.len() > 1 && expected.len() < offsets.len());
    expected.sort_unstable();

    let placement = issuer
        .placement_identity()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let proposal = crate::creature_auto_attack::ProfileAbilityProposal {
        issuer,
        target: deps.actor,
        ability: entry.ability.clone(),
        list: crate::ai_think::profile_schedule::ScheduleList::Attack,
        entry_index,
        magnitude: entry.magnitude,
        range_tiles: entry.range_tiles.unwrap_or(details.range_tiles),
        occurrence: crate::ability::AbilityOccurrence::new(
            &format!("ai-profile:{placement}:1:attack:{entry_index}"),
            crate::ability::RevisionSet::new(
                "ruleset-1",
                "content-1",
                "world-1",
                &entry.ability.revision,
                "sim-1",
            )
            .map_err(debug)?,
        )
        .map_err(debug)?,
        intent: crate::ability::AiAbilityAdapter::normalize("warlock", &["player"])
            .map_err(debug)?,
    };
    let stamp = runtime.issue_owner_work().map_err(debug)?;
    let fence = runtime.owner_fence().map_err(debug)?;
    let scheduled = ScheduledCreatureSourceItems::prepare(
        &runtime,
        fence,
        stamp,
        native,
        &record.profile.target,
        &proposal,
    )
    .map_err(debug)?;
    let objects = deps.door.lock().await;
    for replay in [false, true] {
        let receipt = owner
            .root
            .commit_creature_source_items(
                &permit,
                owner.character,
                owner.holder,
                &runtime,
                fence,
                stamp,
                &deps.room,
                &*objects,
                deps.room.compiled(),
                native,
                &scheduled,
            )
            .await
            .map_err(debug)?;
        assert_eq!(receipt.already_committed, replay);
        let placed: Vec<Vec<u8>> = sqlx::query_scalar(
            "SELECT g.spatial_position FROM game_spell_item_receipts r
             JOIN game_spell_item_lines l USING (transaction_id)
             JOIN game_item_ground_locations g ON g.item_instance_id=l.item_instance_id
             WHERE r.creature_placement=$1 AND r.spell_production_key=$2
               AND l.operation_kind=1 AND l.definition_production_key=$3
             ORDER BY g.spatial_position LIMIT $4",
        )
        .bind(issuer.placement_identity().as_slice())
        .bind(&entry.ability.key)
        .bind(&item.key)
        .bind(i64::try_from(offsets.len() + 1)?)
        .fetch_all(&harness.pool)
        .await?;
        assert_eq!(placed, expected);
    }
    Ok(())
}
