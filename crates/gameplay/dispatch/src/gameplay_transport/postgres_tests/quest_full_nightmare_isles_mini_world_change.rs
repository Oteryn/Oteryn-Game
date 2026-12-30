use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::local;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use super::{
    classic_quest_native_fixtures as classic, qc_pinned_world as pinned,
    questpc6_native_goals_fixtures as kills, scenario_thread,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority as _};
use crate::map::boot;
use oteryn_gameplay_quests::quest::native_kill_goals;
use oteryn_gameplay_quests::quest::world_callbacks::{self, Callback, Position};
use oteryn_protocol_oteryn::{
    world_object::UseDisposition,
    world_spatial::{
        CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1, StepDirection,
        StepDisposition,
    },
};
use oteryn_world_bundle::{bundle, sector::SECTOR_SIZE};
use std::{sync::Arc, time::Instant};

#[test]
fn nightmare_isles_disturbances_hunt_and_teddy() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        let h = Harness::create_with_admission_seed(admin, "nightmare_isles", false, false).await?;
        scenario_thread::with_fixture(h, play).await
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED nightmare_isles duration={:?}",
        start.elapsed()
    );
    Ok(())
}

// Retain the source sectors and compiled daily overlays, including their stack ordinals.
fn crop(points: &[Position]) -> TestResult<(Vec<u8>, boot::BootPins)> {
    let (bytes, pin) = pinned::artifact()?;
    let mut pins = pinned::boot_pins(&pin)?;
    let mut sectors = Vec::new();
    let visited = bundle::visit(&bytes, |_, s| {
        if points
            .iter()
            .map(|p| (p.x, p.y))
            .chain([(pins.start.x, pins.start.y)])
            .any(|(x, y)| {
                s.sx.abs_diff(x / SECTOR_SIZE) <= 1 && s.sy.abs_diff(y / SECTOR_SIZE) <= 1
            })
        {
            sectors.push(s);
        }
        Ok(())
    })?;
    assert_eq!(visited.digest, pins.bundle.digest);
    let mut manifest = visited.manifest;
    manifest.build_class = bundle::BuildClass::NonProduction;
    manifest.spawns = Default::default();
    manifest.npcs = Default::default();
    manifest
        .dropped_teleports
        .retain(|&key| bundle::names_entry(&sectors, key));
    let projected = oteryn_world_bundle::writer::write_with_layers(
        &manifest,
        &sectors,
        &Default::default(),
        &Default::default(),
        &visited.layers,
    )?;
    pins.bundle.digest = projected[projected.len() - bundle::DIGEST..].try_into()?;
    pins.bundle.production = false;
    pins.map_revision = format!(
        "sha256:{}",
        oteryn_world_bundle::npc::hex(&pins.bundle.digest)
    );
    Ok((projected, pins))
}
fn at(c: &Callback) -> TestResult<Position> {
    c.selector
        .position
        .ok_or_else(|| "callback position".into())
}
fn east(p: Position) -> Position {
    Position { x: p.x + 1, ..p }
}
async fn seat(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    p: &AdmittedSession,
    spot: Position,
) -> TestResult {
    o.runtime
        .lock()
        .await
        .place_admitted_respawn(
            p.runtime_actor.ok_or("actor")?,
            p.game_session_id,
            Some(local(spot)),
            |_| true,
        )
        .map_err(debug)?;
    Ok(())
}
async fn play(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let wid = deps.admitted.world_id;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(wid, "content-1")?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native")?;
    let callbacks = world_callbacks::load()?;
    let goal = native_kill_goals::load()?
        .iter()
        .find(|g| g.key.ends_with("/nightmare-isles"))
        .ok_or("hunt")?;
    let diary = callbacks
        .iter()
        .find(|c| c.key == goal.activation)
        .ok_or("diary")?;
    let mut entries: Vec<_> = callbacks
        .iter()
        .filter(|c| c.quest == goal.quest && c.teleport.is_some())
        .collect();
    entries.sort_by_key(|c| c.selector.unique);
    assert_eq!(entries.len(), 3);
    let chest = super::quest_catalogue_chests_fixtures::cases()?
        .into_iter()
        .find(|c| c.claim.ends_with(".nightmare_teddy_quest"))
        .ok_or("drawer")?;
    let (x, y, floor) = chest.position;
    let drawer = Position { x, y, floor };
    let page = at(diary)?;
    let mut points = vec![page, drawer];
    for c in &entries {
        points.push(at(c)?);
    }
    for p in &goal.origins {
        points.push(Position {
            x: p.x,
            y: p.y,
            floor: -i8::try_from(p.floor)?,
        });
    }
    let (bytes, pins) = crop(&points)?;
    let board: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/encounters/world-changes/world-board.json"
    )))?;
    let mut days = Vec::new();
    let mut next = 1;
    for entry in &entries {
        let suffix = entry.key.rsplit('/').next().ok_or("layer")?;
        let (epoch, layer) = (next..next + 100)
            .map(|e| {
                (
                    e,
                    oteryn_gameplay_world_change::daily::roll_calendar(wid.as_bytes(), e, 1, 1)
                        .nightmare_isles,
                )
            })
            .find(|(_, l)| l.ends_with(suffix))
            .ok_or("selected day")?;
        days.push((epoch, layer));
        next = epoch + 1;
    }
    let channel = deps.admitted.channel_id;
    let scene = |(epoch, layer)| -> TestResult<boot::BundleWorld> {
        boot::check(bytes.clone(), pins.clone())
            .map_err(debug)?
            .compose_epoch_layers(epoch, &[layer], &[layer])
            .map_err(debug)?
            .boot(wid, channel, |key| {
                boot::native_item_definition(Some(native), key)
            })
            .map_err(debug)
    };
    let world = scene(days[0])?;
    let origin = local(east(at(entries[0])?));
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        activated.qualified_room(),
        &world,
        deps.admitted.world_id,
        &cells,
    )?;
    let bundle_frame = room.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        bundle_frame,
        room.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        64,
        pin,
    )
    .map_err(debug)?;
    // This generic bundle view has no qualified native onDeath source room.
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, origin)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);
    let (consumer, clock, activation, _) =
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium =
        crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        );
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), deps.admitted.game_session_id);

    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    admitted.item_fence = Some(fence.item_fence());
    deps.bind_lease(fence.item_fence()).await?;
    admitted.runtime_actor = Some(deps.actor);
    // Admission and carried starter bag as in engworldchg_journals.rs:242-287.
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(bundle_frame.as_slice()).execute(&h.pool).await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;

    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate {
                definition: crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    kills::prepare(&owner, &admitted).await?;
    for (i, (entry, (epoch, layer))) in entries.iter().zip(days).enumerate() {
        super::world_journey_day::publish(h, wid, epoch).await?;
        owner.reset_epoch = epoch;
        let day = h.root.world_changes(wid, epoch).await?.ok_or("day")?;
        assert_eq!(day.nightmare_isles, layer);
        let message = layer
            .rsplit('/')
            .next()
            .ok_or("board variant")?
            .replace('-', "_");
        let lines = h
            .root
            .world_board_announcements(&authority, &h.node, fence.item_fence(), epoch)
            .await
            .map_err(debug)?;
        let expected = board[message].as_str().ok_or("board text")?;
        assert!(lines.iter().any(|line| line == expected));
        let current = scene((epoch, layer))?;
        // Each reset boots a different layer under the same bundle digest.
        owner.states.loop_ground.invalidate();
        owner.movement_cells = Arc::new(
            current
                .movement_cells(activated.qualified_room().movement_cells())
                .map_err(debug)?,
        )
        .into();
        let portal = at(entry)?;
        if i == 0 {
            // A free account must neither land on the Isles nor earn the visit.
            owner.premium_coordinator = None;
            seat(&owner, &admitted, east(portal)).await?;
            classic::expect_step(
                &mut owner,
                &mut admitted,
                StepDirection::West,
                StepDisposition::Moved,
            )
            .await?;
            assert_ne!(
                owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(deps.actor)
                    .map_err(debug)?
                    .position(),
                local(entry.teleport.ok_or("landing")?)
            );
            for effect in &entry.storage {
                assert_ne!(
                    super::engworldchg_journals_fixtures::value(h, &effect.track).await?,
                    effect.set
                );
            }
            owner.premium_coordinator = Some(&premium);
        }
        seat(&owner, &admitted, east(portal)).await?;
        classic::expect_step(
            &mut owner,
            &mut admitted,
            StepDirection::West,
            StepDisposition::Moved,
        )
        .await?;
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position(),
            local(entry.teleport.ok_or("landing")?)
        );
        for effect in &entry.storage {
            assert_eq!(
                super::engworldchg_journals_fixtures::value(h, &effect.track).await?,
                effect.set,
                "{}",
                effect.track
            );
        }
        // The walk plans diagonal steps, which the client negotiates.
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[
                    4,
                    6,
                    11,
                    CAPABILITY_PACED_MOVEMENT_V1,
                    15,
                    18,
                    CAPABILITY_DIAGONAL_MOVEMENT_V1,
                ],
            )
            .ok_or("diagonal movement capabilities")?;
        classic::walk_to(&mut owner, &mut admitted, page, 1).await?;
        let ordinal = pinned::ordinal(
            current
                .base()
                .tile(page.x, page.y, page.floor)
                .ok_or("page")?,
            diary.selector.appearance.ok_or("page appearance")?,
            None,
        )?;
        let result = classic::use_object(&mut owner, &mut admitted, page, ordinal).await?;
        assert_eq!(
            result,
            if i + 1 == entries.len() {
                UseDisposition::Committed
            } else {
                UseDisposition::Rejected
            }
        );
        eprintln!("POSTGRES nightmare entrance {layer} diary {result:?}");
    }
    let phase: i64 =
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(&goal.phase)
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(phase, 0);
    for (n, p) in goal
        .origins
        .iter()
        .take(usize::from(goal.count))
        .enumerate()
    {
        let spot = Position {
            x: p.x,
            y: p.y,
            floor: -i8::try_from(p.floor)?,
        };
        seat(&owner, &admitted, east(spot)).await?;
        assert!(
            owner
                .refresh_source_party_presence(
                    admitted.runtime_actor.ok_or("hunter")?,
                    admitted.game_session_id
                )
                .await
        );
        let target = kills::capture_origin(
            &owner,
            &admitted,
            &p.creature,
            local(spot),
            u16::try_from(n + 1)?,
            true,
        )
        .await?;
        super::creature_death_fixtures::drain_deaths(&owner, &admitted, &[]).await?;
        owner
            .runtime
            .lock()
            .await
            .remove_test_actor(target)
            .map_err(debug)?;
        assert_eq!(
            super::engworldchg_journals_fixtures::value(h, &goal.counter).await?,
            i64::try_from(n + 1)?
        );
    }
    assert_eq!(
        super::engworldchg_journals_fixtures::value(h, &goal.counter).await?,
        i64::from(goal.count)
    );
    // Sources for claim-sets/r4_qa_nightmare_isles_mini_world_change.json
    // Crystal 201189f8 data-global/startup/tables/chest.lua:2877-2885 and
    // https://tibia.fandom.com/wiki/Nightmare_Teddy_Quest/Spoiler identify the drawers.
    // quests-00100-00199.json record 73, chosen stages s4-s6, requires the hunt and teddy.
    let completed = async || -> TestResult<bool> {
        let state = h
            .root
            .read_character_quest_state(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        Ok(state
            .states()
            .get(&goal.quest)
            .is_some_and(|row| row.completed))
    };
    assert!(
        !completed().await?,
        "the hunt alone cannot complete the journey"
    );
    // Continue with the islet spawns. The diary has already used source ids
    // 1 through goal.count, which cannot be reused after actor retirement.
    let hunt = oteryn_gameplay_quests::quest::native_kills::claim_counter(&chest.claim)?
        .ok_or("Teddy hunt")?;
    for (index, spawn) in goal
        .origins
        .iter()
        .enumerate()
        .filter(|(_, p)| p.creature == hunt.creature)
        .take(usize::try_from(hunt.maximum)?)
    {
        let spot = Position {
            x: spawn.x,
            y: spawn.y,
            floor: -i8::try_from(spawn.floor)?,
        };
        seat(&owner, &admitted, east(spot)).await?;
        assert!(
            owner
                .refresh_source_party_presence(
                    admitted.runtime_actor.ok_or("hunter")?,
                    admitted.game_session_id
                )
                .await
        );
        let target = kills::capture_origin(
            &owner,
            &admitted,
            &spawn.creature,
            local(spot),
            u16::try_from(index + 1)?,
            true,
        )
        .await?;
        super::creature_death_fixtures::drain_deaths(&owner, &admitted, &[]).await?;
        owner
            .runtime
            .lock()
            .await
            .remove_test_actor(target)
            .map_err(debug)?;
    }
    assert_eq!(
        super::engworldchg_journals_fixtures::value(h, &hunt.track).await?,
        hunt.maximum
    );
    seat(&owner, &admitted, east(drawer)).await?;
    let ordinal = pinned::ordinal(
        world.base().tile(x, y, floor).ok_or("drawers")?,
        chest.appearance,
        Some(chest.unique),
    )?;
    classic::reward(&mut owner, &mut admitted, drawer, ordinal).await?;
    classic::reload_reward(&owner, &admitted, h, &chest.claim, &chest.root).await?;
    let completed = completed().await?;
    assert!(
        completed,
        "the hunt and the once-only teddy must complete the journey"
    );
    eprintln!(
        "POSTGRES nightmare native kills={} reward={} mini_world_change_completed={completed}",
        goal.count, chest.root
    );
    Ok(())
}
