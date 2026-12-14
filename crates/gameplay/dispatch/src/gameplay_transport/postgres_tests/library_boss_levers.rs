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
    let bundle = super::source_world_crop::compile_regions_with_items(
        as_tile([bounds.0[0], bounds.0[1], bounds.1[2]])?,
        as_tile([bounds.1[0], bounds.1[1], bounds.0[2]])?,
        as_tile(start)?,
        |diagnostic| {
            required.clone().any(|&[x, y, z]| {
                (
                    i32::from(diagnostic.x),
                    i32::from(diagnostic.y),
                    -i32::from(diagnostic.floor),
                ) == (x, y, z)
            })
        },
        |key| crate::map::boot::native_item_definition(Some(native), key),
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
                |_, _, _| {},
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
                    |_, _, _| {},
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
                    |_, _, _| {},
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

#[test]
fn ghulosh_beam_lethal_settles_and_returns_the_book() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(|admin| {
        library_activity_scenario(admin, GHULOSH, false)
    })
}

#[test]
fn ghulosh_beam_drains_credited_death_after_contributor_expires() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(|admin| {
        library_activity_scenario(admin, GHULOSH, true)
    })
}

async fn brainstealer_scenario(admin: String) -> TestResult {
    library_activity_scenario(admin, BRAINSTEALER, false).await
}

async fn library_activity_scenario(
    admin: String,
    creature: &str,
    departed_contributor: bool,
) -> TestResult {
    use crate::durability::activity_handoff::ActivityHandoffOwner;
    use crate::gameplay_transport::capabilities::{
        BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
    };
    use crate::map::boot::BundleCollisionIndexExt;
    use oteryn_protocol_oteryn::boss_encounter::{self as wire, BossActivityReply};

    super::reset();
    let slug = match (creature, departed_contributor) {
        (GHULOSH, true) => "ghulosh_beam_departed",
        (GHULOSH, false) => "ghulosh_beam",
        _ => "brainstealer_lever",
    };
    let h = fixture::Harness::create_with_admission_seed(admin, slug, true, false).await?;
    let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
    super::house_transfer_fixtures::prepare_owned_session(&h).await?;
    let (controller, parent, room, candidate, activation) = source_room(creature)?;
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
        &[
            oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
            wire::CAPABILITY_BOSS_ENCOUNTER_V1,
        ],
    )
    .ok_or("boss encounter capability")?;
    super::boss_activity_fixtures::issue_content_and_reset_with_runtime_pin(
        &h,
        &activation,
        &pin,
        &map_revision,
    )
    .await?;
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        &h,
        &owner,
        leader.game_session_id,
    )
    .await?;
    // Keep the Ghulosh target alive while the native attack scheduler rolls for the beam.
    let level = if creature == GHULOSH {
        1999
    } else {
        template.minimum_level()
    };
    super::srx3_activity_source_fixture::prepare_player(&h, &owner, &mut leader, level).await?;
    let peer = if creature == BRAINSTEALER || departed_contributor {
        Some(super::m25_ahau_push_fixtures::prepare_peer_and_party(&h, &owner, &mut leader).await?)
    } else {
        None
    };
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
    let peer = peer.map(|peer| owner.activity_runtimes.current_connection(peer));
    let destination = owner
        .resolve_runtime_view(leader)
        .await
        .map_err(|_| "admitted Instance")?
        .ok_or("resolved Instance owner")?;
    let runtime = destination.runtime.lock().await;
    assert_eq!(runtime.binding().runtime_scope(), instance);
    for member in std::iter::once(leader).chain(peer) {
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
    if creature == GHULOSH {
        drop(runtime);
        return ghulosh_lethal_beam(
            &owner,
            &destination,
            leader,
            peer,
            template.maximum_players(),
        )
        .await;
    }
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

async fn ghulosh_lethal_beam(
    origin: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    leader: crate::gameplay_transport::connection::AdmittedSession,
    departing: Option<crate::gameplay_transport::connection::AdmittedSession>,
    maximum_players: usize,
) -> TestResult {
    use crate::combat::CapturedRewardPrincipal;
    use crate::foundation::{CommandId, CommandRef, ExactActorRef, OwnerDamageCommand};
    use crate::gameplay_transport::connection::{
        ControlLossResult, FreshAdmissionAuthority, GraceExpiryResult,
    };
    use crate::gameplay_transport::kill_reward::{KillSink, record_creature_kill};
    use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
    use oteryn_simulation_determinism::SemanticTimeMicros;
    use std::time::Duration;

    fn find(runtime: &ChannelRuntimeV1, definition: &str) -> Option<ExactActorRef> {
        runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|entry| {
                runtime.matches_live_creature_identity(entry.actor, definition.as_bytes())
            })
            .map(|entry| entry.actor)
    }

    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native gameplay")?;
    let player = leader.runtime_actor.ok_or("admitted player")?;
    let session = leader.game_session_id;
    let entity = {
        let mut runtime = owner.runtime.lock().await;
        if departing.is_none() {
            // Reserve the remaining player slots without registering
            // unpositioned players in the movement census.
            for member in 1..maximum_players {
                let session = super::activity_runtime_fixtures::session(200 + u8::try_from(member)?)?;
                let _reservation = runtime.reserve_fresh_session(session).map_err(fixture::debug)?;
            }
        }
        let visible = runtime.visible_entities();
        let entry = visible
            .players
            .iter()
            .find(|entry| entry.actor == player)
            .ok_or("visible beam target")?;
        oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
            identity: player.placement_identity(),
            generation: entry.generation,
        }
    };
    let started = owner.owner_now().get();

    let (book, boss) = {
        let mut runtime = owner.runtime.lock().await;
        let book = find(&runtime, library::BOOK).ok_or("initial Book from lever")?;
        let boss = find(&runtime, GHULOSH).ok_or("Ghulosh from lever")?;
        let lease = runtime
            .bound_attacker_lease(player, session)
            .map_err(fixture::debug)?;
        let hp = runtime
            .companion_snapshot(book)
            .map_err(fixture::debug)?
            .health;
        let result = runtime
            .borrow_exact_actor_commit_at_us(started)
            .commit_damage_for_bound_attacker(
                book,
                player,
                CommandRef::new(session, CommandId::new(1001).map_err(fixture::debug)?),
                0,
                OwnerDamageCommand {
                    target: library::BOOK.as_bytes(),
                    occurrence: b"book-credit",
                    binding: b"book-credit\0library-beam",
                    damage: hp,
                },
            )
            .map_err(fixture::debug)?;
        assert_eq!(result.health_after, 0);
        let attack = owner.states.attack.try_lock().map_err(fixture::debug)?;
        record_creature_kill(
            &mut runtime,
            KillSink {
                prey: None,
                queue: attack.kills(),
                rewards: native.reward_table(),
                activity: &[],
                charms: None,
            },
            book,
            CapturedRewardPrincipal {
                character: lease.character_id(),
                lease_generation: lease.generation(),
                session,
                actor: player,
            },
            started / 1_000,
            Some(SemanticTimeMicros::from_micros(started)),
        );
        (book, boss)
    };
    assert!(
        owner.drive_head_source_death().await,
        "the ordinary Book death leaves the queue"
    );
    let contributor = departing.unwrap_or(leader);
    let contributor_actor = contributor.runtime_actor.ok_or("admitted contributor")?;
    let helper = {
        let mut runtime = owner.runtime.lock().await;
        let helper =
            find(&runtime, library::CONCENTRATED_DEATH).ok_or("helper from queued Book death")?;
        let hp = runtime
            .companion_snapshot(helper)
            .map_err(fixture::debug)?
            .health;
        let result = runtime
            .borrow_exact_actor_commit_at_us(owner.owner_now().get())
            .commit_damage_for_bound_attacker(
                helper,
                contributor_actor,
                CommandRef::new(
                    contributor.game_session_id,
                    CommandId::new(1002).map_err(fixture::debug)?,
                ),
                0,
                OwnerDamageCommand {
                    target: library::CONCENTRATED_DEATH.as_bytes(),
                    occurrence: b"helper-credit",
                    binding: b"helper-credit\0library-beam",
                    damage: hp - 1_200,
                },
            )
            .map_err(fixture::debug)?;
        assert_eq!(result.health_after, 1_200);
        let hp = runtime
            .companion_snapshot(boss)
            .map_err(fixture::debug)?
            .maximum_health;
        runtime
            .set_test_creature_health(boss, hp * 75 / 100)
            .map_err(fixture::debug)?;
        helper
    };

    if let Some(departing) = departing {
        let entity = {
            let runtime = owner.runtime.lock().await;
            let visible = runtime.visible_entities();
            let entry = visible
                .players
                .iter()
                .find(|entry| entry.actor == contributor_actor)
                .ok_or("visible contributor")?;
            oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                identity: contributor_actor.placement_identity(),
                generation: entry.generation,
            }
        };
        let entered = std::sync::Arc::new(tokio::sync::Notify::new());
        let resume = std::sync::Arc::new(tokio::sync::Notify::new());
        let read = crate::gameplay_transport::inspection::PAUSE_PUBLICATION.scope(
            std::cell::Cell::new(Some((entered.clone(), resume.clone()))),
            owner.inspection_command(
                departing,
                1003,
                oteryn_protocol_oteryn::inspection::Request::Player(entity),
                None,
            ),
        );
        let lose_control = async {
            let paused = tokio::time::timeout(Duration::from_secs(1), entered.notified()).await;
            let lost = origin.lose_control(departing, Duration::ZERO, None).await;
            resume.notify_one();
            paused?;
            assert_eq!(lost, ControlLossResult::Recorded);
            Ok::<(), Box<dyn std::error::Error>>(())
        };
        let (inspection, lost) = tokio::join!(read, lose_control);
        lost?;
        assert_eq!(
            inspection.status, 2,
            "an inspection may not publish after the reader has lost control"
        );
        // Expiry first returns the lost Instance member to its origin.
        assert_eq!(
            origin.expire_control_loss(departing).await,
            GraceExpiryResult::Unknown,
        );
        let returned = origin.activity_runtimes.current_connection(departing);
        assert_ne!(returned.game_session_id, departing.game_session_id);
        assert_eq!(
            origin.expire_control_loss(returned).await,
            GraceExpiryResult::Released,
        );
        let mut runtime = owner.runtime.lock().await;
        assert!(matches!(
            runtime.borrow_combat_death().top_damage_contributor(helper),
            Ok(oteryn_gameplay_entities::carrier::TopDamagePrincipal::Gone)
        ));
    }

    let room = owner.rooms().gate_monster_ai().ok_or("combat room")?;
    // Find a clear line inside the boss room, independent of the entry alcove.
    let (player_at, boss_at, helper_at, direction) = {
        let mut runtime = owner.runtime.lock().await;
        let center = runtime
            .read_actor_position(boss)
            .map_err(fixture::debug)?
            .position();
        let open = |at: MovementLocalPosition| {
            room.movement_cells()
                .spell_tiles()
                .lookup(
                    room.movement_cells().scope(),
                    crate::content::LogicalCell {
                        x: at.x,
                        y: at.y,
                        z: i32::from(at.floor),
                    },
                )
                .is_ok_and(|cell| {
                    let flags = cell.flags();
                    !(flags.block_solid
                        || flags.block_projectile
                        || flags.floor_change
                        || flags.protection_zone)
                })
        };
        let (player_at, boss_at, helper_at, direction) = (-4..=4)
            .flat_map(|dx| {
                (-4..=4).map(move |dy| MovementLocalPosition {
                    x: center.x + dx,
                    y: center.y + dy,
                    ..center
                })
            })
            .filter(|&at| open(at))
            .find_map(|player_at| {
                [
                    (0, -1, StepDirection::South),
                    (0, 1, StepDirection::North),
                    (-1, 0, StepDirection::East),
                    (1, 0, StepDirection::West),
                ]
                .into_iter()
                .find_map(|(dx, dy, away)| {
                    let at = |n| MovementLocalPosition {
                        x: player_at.x + n * dx,
                        y: player_at.y + n * dy,
                        ..player_at
                    };
                    (-5..=3)
                        .all(|n| open(at(n)))
                        .then(|| (player_at, at(3), at(1), away))
                })
            })
            .ok_or("walkable beam line inside the Ghulosh room")?;
        let before = runtime
            .read_actor_position(player)
            .map_err(fixture::debug)?;
        runtime
            .relocate_arena_player(player, session, before, player_at)
            .map_err(fixture::debug)?;
        (player_at, boss_at, helper_at, direction)
    };
    let started = owner.owner_now().get();
    let _clock = owner.freeze_owner_clock_for_test();
    let entered = std::sync::Arc::new(tokio::sync::Notify::new());
    let resume = std::sync::Arc::new(tokio::sync::Notify::new());
    let returning = std::sync::Arc::new(tokio::sync::Notify::new());
    let finish_return = std::sync::Arc::new(tokio::sync::Notify::new());
    {
        let mut states = owner.states.spell_states.lock().await;
        states.native_profile_pass.ghulosh_map_read_pause = Some((entered.clone(), resume.clone()));
        states.native_profile_pass.ghulosh_profile_return_pause =
            Some((returning.clone(), finish_return.clone()));
    }
    let mut step_completed = false;
    let mut inspections_completed = 0;
    let mut runtime_was_available = false;
    let mut death_time = None;
    for turn in 1..=120 {
        {
            let mut runtime = owner.runtime.lock().await;
            for (actor, at) in [(boss, boss_at), (helper, helper_at)] {
                let before = runtime.read_actor_position(actor).map_err(fixture::debug)?;
                if before.position() != at {
                    runtime
                        .borrow_movement_position()
                        .commit_creature_relocation(actor, before, at)
                        .map_err(fixture::debug)?;
                }
            }
        }
        let now = SemanticTimeMicros::from_micros(started + turn * 1_000_000);
        owner
            .states
            .test_owner_time
            .store(now.get() + 1, std::sync::atomic::Ordering::Relaxed);
        let finished = tokio::sync::Notify::new();
        let drive = async {
            owner.drain_monster_melee_at(now).await;
            finished.notify_one();
        };
        let observe = async {
            let mut moved_during_read = false;
            loop {
                tokio::select! {
                    () = returning.notified() => {
                        let lookup = tokio::time::timeout(
                            Duration::from_secs(1), origin.resolve_runtime_view(leader),
                        ).await;
                        finish_return.notify_one();
                        assert!(matches!(lookup, Ok(Ok(Some(_)))), "the Instance lookup completes before the profile holder returns");
                        runtime_was_available = true;
                    }
                    () = entered.notified() => {
                        assert!(owner.runtime.try_lock().is_ok(), "beam Map DATA must leave the Instance runtime available");
                        if step_completed {
                            if departing.is_none() {
                                // Every retry overlaps successful read-only traffic, with
                                // the selected target's pose held fixed throughout.
                                let result = tokio::time::timeout(
                                    Duration::from_secs(1),
                                    async {
                                        for id in 1003..1006 {
                                            let reply = owner.inspection_command(
                                                leader,
                                                id,
                                                oteryn_protocol_oteryn::inspection::Request::Player(entity),
                                                None,
                                            ).await;
                                            if reply.status != 1 {
                                                return false;
                                            }
                                        }
                                        true
                                    },
                                )
                                .await;
                                resume.notify_one();
                                assert!(matches!(result, Ok(true)),
                                    "the player inspection completes during the beam's Map read");
                                inspections_completed += 1;
                                continue;
                            }
                            owner.states.spell_states.lock().await.native_profile_pass.ghulosh_map_read_pause = None;
                            resume.notify_one();
                            continue;
                        }
                        let moved = tokio::time::timeout(
                            Duration::from_secs(1), owner.paced_step(player, session, direction),
                        ).await;
                        resume.notify_one();
                        assert!(matches!(moved, Ok((step, _)) if step.disposition == StepDisposition::Moved),
                            "a same-Instance STEP completes during the beam's Map read: {moved:?}");
                        moved_during_read = true;
                        let mut runtime = owner.runtime.lock().await;
                        let before = runtime.read_actor_position(player).map_err(fixture::debug)?;
                        runtime.relocate_arena_player(player, session, before, player_at)
                            .map_err(fixture::debug)?;
                    }
                    () = finished.notified() => break,
                }
            }
            Ok::<bool, Box<dyn std::error::Error>>(moved_during_read)
        };
        let ((), observed) = tokio::join!(drive, observe);
        let runtime = owner.runtime.lock().await;
        if observed? {
            assert_eq!(
                runtime.live_creature_health(helper),
                Some(1_200),
                "the intervening STEP invalidates the retained map observation"
            );
            step_completed = true;
        }
        if let Some(notice) = runtime
            .next_source_creature_death()
            .map_err(fixture::debug)?
        {
            assert_eq!(notice.actor(), helper);
            death_time = notice.enqueued_at_us();
            break;
        }
    }
    let death_time = death_time.ok_or("scheduled Deathgaze beam killed credited helper")?;
    let end = death_time + Duration::from_secs(12).as_micros() as u64;
    for now in [
        death_time,
        death_time + 4_000_000,
        death_time + 6_000_000,
        death_time + 8_000_000,
        death_time + 10_000_000,
        end,
    ] {
        // A retained profile cursor may precede the queued death at the same deadline.
        for _ in 0..4 {
            owner
                .drain_monster_melee_at(SemanticTimeMicros::from_micros(now))
                .await;
        }
    }
    let runtime = owner.runtime.lock().await;
    assert!(
        !runtime.has_pending_source_creature_deaths(),
        "the credited beam death left the production queue"
    );
    let returned =
        find(&runtime, library::BOOK).ok_or("Book returned through its scheduled owner")?;
    assert_ne!(book, returned);
    assert!(
        runtime.read_actor_position(book).is_err()
            && runtime.read_actor_position(helper).is_err(),
        "both completed helper deaths release their physical actor slots"
    );
    assert!(runtime.retains_corpse_projection(book));
    if departing.is_none() {
        assert!(inspections_completed > 0);
    }
    assert!(
        runtime_was_available,
        "the scheduled beam reached its detached map read"
    );
    assert!(
        step_completed,
        "the same-Instance STEP ran during the scheduled beam"
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED ghulosh_lethal_beam departed={}",
        departing.is_some()
    );
    Ok(())
}
