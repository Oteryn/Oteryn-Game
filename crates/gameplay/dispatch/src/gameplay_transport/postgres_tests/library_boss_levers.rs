//! The shipped World geometry and native profiles enter the production activity qualifier.
use super::{TestResult, fixture};
use crate::content::bosses::activity_template::{
    BossLeverCandidate, captured_boss_levers, library,
};
use crate::content::{ContentActivationController, NativeEntryStart, QualifiedNativeEntryRoom};
use crate::foundation::{
    ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition, NodeId, RuntimeScopeRefV1,
};
use crate::gameplay_transport::monster_profile_cycle::native_callbacks::{
    NativeCallbacks, ghulosh,
};
use crate::map::overlay::TilePos;

const BRAINSTEALER: &str = "oteryn:creature.the_brainstealer";
const GHULOSH: &str = "oteryn:creature.ghulosh";

#[test]
fn library_levers_qualify_against_the_shipped_world() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            for creature in [BRAINSTEALER, GHULOSH] {
                let (controller, parent, room, candidate, _) =
                    source_room(creature).map_err(|error| format!("{creature}: {error}"))?;
                let template = controller
                    .qualify_activity_template(&parent, &room, "content-1", &candidate)
                    .map_err(|error| format!("{creature}: {error:?}"))?;
                assert_eq!(template.creature_key(), creature);
            }
            Ok(())
        })?
        .join()
        .map_err(|_| "library boss qualification thread panicked")??;
    Ok(())
}

fn source_room(
    creature: &str,
) -> TestResult<(
    ContentActivationController,
    QualifiedNativeEntryRoom,
    QualifiedNativeEntryRoom,
    BossLeverCandidate,
    ChannelContentPin,
)> {
    let world = fixture::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let parent = activation.qualified_room().clone();
    let native = controller
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("native gameplay")?;
    let candidate = captured_boss_levers()
        .map_err(fixture::debug)?
        .into_iter()
        .find(|candidate| candidate.creature_key.as_deref() == Some(creature))
        .ok_or("source lever")?;
    let low = candidate.zone_from.ok_or("room lower bound")?;
    let high = candidate.zone_to.ok_or("room upper bound")?;
    let exit = candidate.exit_position.ok_or("source exit")?;
    let start = *candidate
        .lever_positions
        .get(1)
        .ok_or("second staging pad")?;
    let anchors = candidate
        .lever_positions
        .iter()
        .copied()
        .chain([low, high, exit]);
    let bounds = anchors.fold((start, start), |(mut min, mut max), cell| {
        for (axis, value) in cell.into_iter().enumerate() {
            min[axis] = min[axis].min(value);
            max[axis] = max[axis].max(value);
        }
        (min, max)
    });
    let as_tile = |[x, y, z]: [i32; 3]| -> TestResult<TilePos> {
        Ok(TilePos {
            x: u16::try_from(x)?,
            y: u16::try_from(y)?,
            floor: -i8::try_from(z)?,
        })
    };
    let required = candidate
        .lever_positions
        .iter()
        .chain(&candidate.entry_positions)
        .chain(candidate.boss_position.iter())
        .chain(candidate.exit_position.iter());
    let bundle = super::source_world_crop::compile_regions(
        as_tile([bounds.0[0], bounds.0[1], bounds.1[2]])?,
        as_tile([bounds.1[0], bounds.1[1], bounds.0[2]])?,
        as_tile(start)?,
        native,
        |diagnostic| {
            required.clone().any(|&[x, y, z]| {
                (
                    i32::from(diagnostic.x),
                    i32::from(diagnostic.y),
                    -i32::from(diagnostic.floor),
                ) == (x, y, z)
            })
        },
    )?;
    let cells = bundle
        .movement_cells(parent.movement_cells())
        .map_err(fixture::debug)?;
    let room = parent
        .bundle_view(
            cells,
            bundle.frame_binding_digest(world),
            bundle.map_revision_digest(),
            NativeEntryStart {
                x: start[0],
                y: start[1],
                floor: i16::try_from(start[2])?,
            },
        )
        .ok_or("World bundle activity room")?;
    Ok((
        controller,
        parent,
        room,
        candidate,
        activation.into_channel_pin(),
    ))
}

#[test]
fn ghulosh_deathgaze_reverts_after_reflection_hit() -> TestResult {
    run_ghulosh(1)
}

#[test]
fn ghulosh_third_stage_needs_three_reflections() -> TestResult {
    run_ghulosh(3)
}

fn run_ghulosh(stages: usize) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || ghulosh_scenario(stages).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "Ghulosh activity thread panicked")??;
    Ok(())
}

fn ghulosh_scenario(stages: usize) -> TestResult {
    use crate::foundation::OwnerDamageCommand;

    let (controller, parent, room, candidate, _) = source_room(GHULOSH)?;
    let template = controller
        .qualify_activity_template(&parent, &room, "content-1", &candidate)
        .map_err(fixture::debug)?;
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let pin = template.issue_runtime_pin(active).map_err(fixture::debug)?;
    let instance = fixture::id(88);
    let scope = RuntimeScopeRefV1::instance(pin.world_id(), instance).map_err(fixture::debug)?;
    let room = template
        .room()
        .for_activity_instance(instance)
        .ok_or("bounded Instance")?;
    let mut runtime = ChannelRuntimeV1::from_committed_scope_assignment(
        scope,
        NodeId::decode(&fixture::id(87)).map_err(fixture::debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        template.maximum_players() + template.library_creature_slots(),
        pin,
    )
    .map_err(fixture::debug)?;
    runtime
        .install_companion_policies(
            native
                .activity_creature_policies(&template)
                .map_err(fixture::debug)?,
        )
        .map_err(fixture::debug)?;
    let boss = runtime
        .realize_activity_boss(&template, active)
        .map_err(fixture::debug)?;
    ghulosh::spawn_initial(&mut runtime, &room).map_err(|_| "source helper births")?;
    let callbacks = NativeCallbacks::default();
    callbacks
        .register_ghulosh(template.template_key(), &runtime, &room, active)
        .map_err(|_| "current Ghulosh callback owner")?;
    let find = |runtime: &ChannelRuntimeV1, key: &str| {
        runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|entry| runtime.matches_live_creature_identity(entry.actor, key.as_bytes()))
            .map(|entry| entry.actor)
            .ok_or_else(|| format!("no live {key}"))
    };
    let book = find(&runtime, library::BOOK)?;
    let book_state = runtime.companion_snapshot(book).map_err(fixture::debug)?;
    runtime
        .borrow_exact_actor_commit_at_us(100)
        .commit_damage(
            book,
            OwnerDamageCommand {
                target: library::BOOK.as_bytes(),
                occurrence: b"book-death",
                binding: b"book-death\0book-death",
                damage: book_state.health,
            },
        )
        .map_err(fixture::debug)?;
    let notice = runtime
        .next_source_creature_death()
        .map_err(fixture::debug)?
        .ok_or("native Book death notice")?;
    let death = runtime
        .begin_source_creature_death(&notice)
        .map_err(fixture::debug)?;
    assert_eq!(death.events()[0].name(), library::DEATH_CALLBACK);
    assert!(
        callbacks
            .ghulosh_death(
                &mut runtime,
                &room,
                &death,
                notice.enqueued_at_us().ok_or("Book death clock")?
            )
            .map_err(|_| "Book death callback")?
    );
    runtime
        .acknowledge_source_creature_death_event(&death, &death.events()[0])
        .map_err(fixture::debug)?;
    runtime
        .finish_source_creature_death_task(&death)
        .map_err(fixture::debug)?;
    let helper = find(&runtime, library::CONCENTRATED_DEATH)?;
    let helper_state = runtime.companion_snapshot(helper).map_err(fixture::debug)?;
    assert_eq!(helper_state.health, 10_000);
    assert_eq!(helper_state.position, book_state.position);
    let mut sequence = 101;
    for (stage, percent) in [75, 50, 25].into_iter().enumerate().take(stages) {
        let before = runtime.companion_snapshot(boss).map_err(fixture::debug)?;
        let health = before.maximum_health * percent / 100;
        runtime
            .set_test_creature_health(boss, health)
            .map_err(fixture::debug)?;
        callbacks
            .ghulosh_think_for_test(&mut runtime, &room, boss, sequence)
            .map_err(|_| "native phase think")?;
        let transformed = runtime.companion_snapshot(boss).map_err(fixture::debug)?;
        assert_eq!(transformed.health, health);
        assert_eq!(transformed.position, before.position);
        assert_eq!(transformed.state.policy.definition_key, library::DEATHGAZE);
        callbacks
            .commit_ghulosh_beam(
                &mut runtime,
                &room,
                boss,
                &format!("miss-{stage}"),
                &[],
                1200,
                sequence,
            )
            .map_err(|_| "beam outside the helper's tile")?;
        assert_eq!(
            runtime.live_creature_health(boss),
            u64::try_from(health).ok()
        );
        let hits = if stage == 2 { 3 } else { 1 };
        for hit in 1..=hits {
            let before = runtime.companion_snapshot(boss).map_err(fixture::debug)?;
            let occurrence = format!("reflection-{stage}-{hit}");
            callbacks
                .commit_ghulosh_beam(
                    &mut runtime,
                    &room,
                    boss,
                    &occurrence,
                    &[helper_state.position],
                    1200,
                    sequence,
                )
                .map_err(|_| "committed beam reflection")?;
            let after = runtime.companion_snapshot(boss).map_err(fixture::debug)?;
            assert!((6000..=8600).contains(&(before.health - after.health)));
            assert_eq!(
                after.state.policy.definition_key,
                if hit == hits {
                    GHULOSH
                } else {
                    library::DEATHGAZE
                }
            );
            callbacks
                .commit_ghulosh_beam(
                    &mut runtime,
                    &room,
                    boss,
                    &occurrence,
                    &[helper_state.position],
                    1200,
                    sequence,
                )
                .map_err(|_| "replayed beam")?;
            assert_eq!(
                runtime.live_creature_health(boss),
                u64::try_from(after.health).ok()
            );
            sequence += 1;
        }
    }
    let helper_health = runtime
        .companion_snapshot(helper)
        .map_err(fixture::debug)?
        .health;
    let death_us = sequence + 100;
    runtime
        .borrow_exact_actor_commit_at_us(death_us)
        .commit_damage(
            helper,
            OwnerDamageCommand {
                target: library::CONCENTRATED_DEATH.as_bytes(),
                occurrence: b"helper-death",
                binding: b"helper-death\0helper-death",
                damage: helper_health,
            },
        )
        .map_err(fixture::debug)?;
    let notice = runtime
        .next_source_creature_death()
        .map_err(fixture::debug)?
        .ok_or("native Concentrated Death notice")?;
    let death = runtime
        .begin_source_creature_death(&notice)
        .map_err(fixture::debug)?;
    assert!(
        callbacks
            .ghulosh_death(
                &mut runtime,
                &room,
                &death,
                notice.enqueued_at_us().ok_or("Concentrated Death clock")?
            )
            .map_err(|_| "Concentrated Death callback")?
    );
    use crate::map::boot::BundleCollisionIndexExt;
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        room.movement_cells().index()
    else {
        return Err("scoped map".into());
    };
    let book_tile = TilePos {
        x: 32755,
        y: 32716,
        floor: -10,
    };
    for (index_in_schedule, seconds) in [4, 6, 8, 10, 12].into_iter().enumerate() {
        let at = death_us + seconds * 1_000_000;
        assert_eq!(
            callbacks.next_source_due_time().map_err(|_| "due clock")?,
            Some(at)
        );
        callbacks
            .ghulosh_return_for_test(&mut runtime, &room, at - 1)
            .map_err(|_| "early return clock")?;
        assert!(find(&runtime, library::BOOK).is_err());
        callbacks
            .ghulosh_return_for_test(&mut runtime, &room, at)
            .map_err(|_| "due return clock")?;
        let teleport = index
            .map()
            .facts
            .movement_effects_since(0)
            .into_iter()
            .filter(|(_, pos, effect)| (*pos, *effect) == (book_tile, 11))
            .count();
        assert_eq!(teleport, (index_in_schedule + 1).min(4));
    }
    let book = find(&runtime, library::BOOK)?;
    assert_eq!(
        runtime
            .companion_snapshot(book)
            .map_err(fixture::debug)?
            .position,
        MovementLocalPosition {
            x: 32755,
            y: 32716,
            floor: 10
        }
    );
    assert_eq!(callbacks.next_due_time(), None);
    Ok(())
}

#[test]
fn brainstealer_lever_admits_party_and_spawns_boss() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(brainstealer_scenario)
}

async fn brainstealer_scenario(admin: String) -> TestResult {
    use crate::durability::activity_handoff::ActivityHandoffOwner;
    use crate::gameplay_transport::capabilities::{
        BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
    };
    use crate::map::boot::BundleCollisionIndexExt;
    use oteryn_protocol_oteryn::boss_encounter::{self as wire, BossActivityReply};

    super::reset();
    let h = fixture::Harness::create_with_admission_seed(admin, "brainstealer_lever", true, false)
        .await?;
    let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
    super::house_transfer_fixtures::prepare_owned_session(&h).await?;
    let (controller, parent, room, candidate, activation) = source_room(BRAINSTEALER)?;
    let active = controller.active().ok_or("active content")?;
    let template = controller
        .qualify_activity_template(&parent, &room, "content-1", &candidate)
        .map_err(fixture::debug)?;
    let entry = room.entry_start();
    let pin = ChannelContentPin::from_activation(
        room.movement_cells().scope().world_id,
        active.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (entry.x, entry.y, entry.floor),
    );
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        room.movement_cells().index()
    else {
        return Err("authored bundle geometry".into());
    };
    let map_revision = crate::map::overlay::map_revision(index.map().overlay.base());
    let cells = room.movement_cells().clone();
    let mut deps = super::Dependencies::with_content(
        pin.clone(),
        parent,
        crate::spell::cast::v1_spell_book().map_err(fixture::debug)?,
    )?;
    deps.combat_room = Some(room);
    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(fixture::debug)?;
    let mut owner = deps.owner(&h, &authority);
    owner.evidence = &evidence.evidence;
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    let mut leader = deps.admitted;
    leader.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[wire::CAPABILITY_BOSS_ENCOUNTER_V1],
    )
    .ok_or("boss encounter capability")?;
    super::boss_activity_fixtures::issue_content_and_reset_with_runtime_pin(
        &h,
        &activation,
        &pin,
        &map_revision,
    )
    .await?;
    super::srx3_activity_source_fixture::prepare_player(
        &h,
        &owner,
        &mut leader,
        template.minimum_level(),
    )
    .await?;
    let peer =
        super::m25_ahau_push_fixtures::prepare_peer_and_party(&h, &owner, &mut leader).await?;
    owner
        .activity_runtimes
        .register_template(&template)
        .map_err(|_| "register qualified template")?;
    ActivityHandoffOwner::new(h.root.clone())
        .publish_qualified_boss_rooms(&h.node, std::slice::from_ref(&template))
        .await?;
    let instance = super::activity_runtime_fixtures::allocate_ready_instance(&h, 88).await?;
    let (_, reply, barrier) =
        super::boss_activity_fixtures::exchange(&owner, &mut leader, template.boss_key(), true)
            .await?;
    assert!(
        matches!(reply, BossActivityReply::Accepted { .. }),
        "{reply:?}"
    );
    assert!(barrier.is_some());
    let peer = owner.activity_runtimes.current_connection(peer);
    let destination = owner
        .resolve_runtime_view(leader)
        .await
        .map_err(|_| "admitted Instance")?
        .ok_or("resolved Instance owner")?;
    let runtime = destination.runtime.lock().await;
    assert_eq!(runtime.binding().runtime_scope(), instance);
    for member in [leader, peer] {
        assert_eq!(
            member
                .item_fence
                .ok_or("admitted member fence")?
                .runtime_scope,
            instance
        );
        let actor = member.runtime_actor.ok_or("admitted member")?;
        let position = runtime
            .read_actor_position(actor)
            .map_err(fixture::debug)?
            .position();
        let entry = template.entry_positions()[0];
        assert_eq!(
            position,
            MovementLocalPosition {
                x: entry.x,
                y: entry.y,
                floor: i16::try_from(entry.z)?
            }
        );
    }
    let creatures = runtime.visible_entities().creatures;
    assert_eq!(creatures.len(), 1);
    let boss = runtime
        .companion_snapshot(creatures[0].actor)
        .map_err(fixture::debug)?;
    let at = template.boss_position();
    assert_eq!(boss.state.policy.definition_key, BRAINSTEALER);
    assert_eq!(
        boss.position,
        MovementLocalPosition {
            x: at.x,
            y: at.y,
            floor: i16::try_from(at.z)?
        }
    );
    Ok(())
}
