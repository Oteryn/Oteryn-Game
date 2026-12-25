use super::fixture::{Harness, debug, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{
    NativeEntryStart, ProjectV2AbilityEffect, ProjectV2AuthoringProfileData,
    ProjectV2InlineEffectOperation, creature_attack_geometry,
};
use crate::durability::creature_source_items::ScheduledCreatureSourceItems;
use crate::durability::native_world_items::SpellGroundTarget;
use crate::durability::{
    DurabilityRoot, with_commit_transport_loss, with_single_stalled_commit_response,
};
use crate::foundation::{ChannelContentPin, MovementLocalPosition};
use crate::gameplay_transport::{fixture_checkout, monster_profile_cycle::source_items};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cast {
    /// The database turn writes the fields itself.
    Database,
    /// A memory turn queued the cast; another owner has the write connection.
    HolderBusy,
    /// The transport fails before COMMIT is sent: nothing was written.
    CommitNotSent,
    /// COMMIT succeeded and its answer never came.
    CommitAnswerLost,
}

#[test]
fn warlock_field_cast_commits_only_present_tiles_and_replays_postgres() -> TestResult {
    run_case("warlock_field_footprint", Cast::Database)
}

#[test]
fn a_field_cast_decided_in_memory_waits_for_a_busy_connection_postgres() -> TestResult {
    run_case("warlock_field_busy", Cast::HolderBusy)
}

#[test]
fn a_field_cast_decided_in_memory_is_kept_when_its_commit_was_not_sent_postgres() -> TestResult {
    run_case("warlock_field_unsent", Cast::CommitNotSent)
}

#[test]
fn a_field_cast_decided_in_memory_is_written_once_after_a_lost_answer_postgres() -> TestResult {
    run_case("warlock_field_unknown", Cast::CommitAnswerLost)
}

fn run_case(name: &'static str, cast: Cast) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || {
        run(async move |admin| {
            let harness = Harness::create_with_admission_seed(admin, name, false, false).await?;
            let result = exercise(&harness, cast).await;
            let cleanup = harness.cleanup().await;
            result?;
            cleanup?;
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

async fn exercise(harness: &Harness, cast: Cast) -> TestResult {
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
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("spell lane")?;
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
                (caster_x, start.y, start.floor),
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
    let placed = async || -> TestResult<(i64, Vec<Vec<u8>>)> {
        let receipts = sqlx::query_scalar(
            "SELECT count(*) FROM game_spell_item_receipts
             WHERE creature_placement=$1 AND spell_production_key=$2",
        )
        .bind(issuer.placement_identity().as_slice())
        .bind(&entry.ability.key)
        .fetch_one(&harness.pool)
        .await?;
        let fields = sqlx::query_scalar(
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
        Ok((receipts, fields))
    };
    if cast != Cast::Database {
        // The turn copies its cast, twice here: a repeat of one occurrence must not
        // write again. Its guards end before the write.
        let mut capture = || {
            source_items::capture(
                &mut runtime,
                &deps.room,
                native,
                std::slice::from_ref(&proposal),
            )
        };
        let (casts, repeated) = (capture(), capture());
        assert_eq!((casts.len(), repeated.len()), (1, 1));
        drop(runtime);
        let queue = async |casts| {
            let mut states = owner.states.spell_states.lock().await;
            states.native_profile_pass.queue_source_casts(casts);
        };
        let waiting = async || {
            let states = owner.states.spell_states.lock().await;
            states.native_profile_pass.has_source_casts()
        };
        let flush = || owner.flush_source_casts(&permit, &deps.room, native);
        // The game reopens the write connection outside a turn. The spell lane that this test
        // keeps for its flushes forbids a wait to its own owner, so another owner waits.
        let ready = || DurabilityRoot::with_holder_owner(owner.root.await_ready());
        let nothing = (0, Vec::new());
        let once = (1, expected);
        queue(casts).await;
        match cast {
            Cast::CommitNotSent => {
                let armed = std::sync::Arc::new(AtomicBool::new(true));
                with_commit_transport_loss(std::sync::Arc::clone(&armed), flush()).await;
                assert!(!armed.load(Ordering::Relaxed), "the cast reached COMMIT");
                assert_eq!(placed().await?, nothing);
                assert!(waiting().await, "an unknown cast stays queued");
                ready().await?;
            }
            Cast::CommitAnswerLost => {
                let ((), stalled) = with_single_stalled_commit_response(0, flush()).await;
                assert!(stalled, "the cast reached COMMIT");
                assert_eq!(placed().await?, once);
                assert!(waiting().await, "an unknown cast stays queued");
                ready().await?;
            }
            _ => {
                let held = fixture_checkout(owner.root.checkout_semantic_pass())?;
                flush().await;
                assert_eq!(placed().await?, nothing);
                assert!(waiting().await, "a refused cast stays queued");
                held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            }
        }
        flush().await;
        assert!(!waiting().await, "the cast is settled");
        assert_eq!(placed().await?, once);
        queue(repeated).await;
        flush().await;
        assert!(!waiting().await, "the repeat is settled");
        assert_eq!(placed().await?, once);
        return Ok(());
    }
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
        assert_eq!(placed().await?.1, expected);
    }
    Ok(())
}
