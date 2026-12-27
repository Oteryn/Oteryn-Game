//! World passages are independent, repeatable moves. No journal or reward claim.
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult,
    classic_quest_native_fixtures::walkable,
    explorer_society_journey_fixtures::relocate,
    fixture::{Harness, debug, id, run},
    full_world_support::{ledger, position},
    prepare_current_session,
    quest_world_callbacks_fixtures::local,
    questpc8_authored_programmes_fixtures::{object_target, use_target},
};
use crate::{
    content::channel_content_pin::ChannelContentPin,
    foundation::ChannelRuntimeV1,
    gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    map::overlay::TilePos,
};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    world_callbacks::{self, Callback, Position, Trigger},
};
use oteryn_protocol_oteryn::{world_object::UseDisposition, world_spatial::StepDirection};
use std::{sync::Arc, time::Instant};

const NAME: &str = "world_passages";

#[test]
fn world_passages_slice() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let start = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, || {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
                let result = journey(&h).await;
                h.cleanup().await?;
                result
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

struct Passage {
    row: &'static Callback,
    at: Position,
    ordinal: u8,
    to: Position,
}

fn routes() -> TestResult<Vec<Passage>> {
    let mut routes = Vec::new();
    for row in world_callbacks::embedded_callbacks()?
        .iter()
        .filter(|r| r.quest == "oteryn:quest.authored.world_passages")
    {
        let (at, ordinal) = if let Some(n) = &row.selector.native {
            (n.position, n.ordinal)
        } else {
            (
                row.selector.position.ok_or("position")?,
                u8::try_from(row.selector.ordinal.ok_or("ordinal")?)?,
            )
        };
        let to = row.teleport.ok_or("destination")?;
        assert!(!row.has_state() && row.offerings.is_empty());
        routes.push(Passage {
            row,
            at,
            ordinal,
            to,
        });
    }
    // Compare the set with all three authored documents so a missing loader entry fails.
    let mut expected = std::collections::BTreeSet::new();
    for name in ["objects", "oramond", "passages"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../../content/quests/world-callbacks/r4_travel_{name}.json"
        ));
        let doc: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
        for row in doc["callbacks"].as_array().ok_or("callback rows")? {
            if row["quest"] == "oteryn:quest.authored.world_passages" {
                assert!(expected.insert(row["key"].as_str().ok_or("key")?.to_owned()));
            }
        }
    }
    assert_eq!(expected, routes.iter().map(|r| r.row.key.clone()).collect());
    routes.sort_by(|a, b| a.row.key.cmp(&b.row.key));
    // Crystal elevator.lua starts with the base downstairs. Ride it up and back.
    let down = routes
        .iter()
        .position(|r| r.row.key.ends_with("/oramond-elevator-down"))
        .ok_or("lift down")?;
    let up = routes
        .iter()
        .position(|r| r.row.key.ends_with("/oramond-elevator-up"))
        .ok_or("lift up")?;
    routes.swap(down, up);
    Ok(routes)
}

// Compile the original B3 floors containing the approaches, selectors and landings.
fn world(
    routes: &[Passage],
    start: TilePos,
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::bundle;
    use oteryn_world_bundle_compiler::{compile, project, source};
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut regions: Vec<_> = routes
        .iter()
        .flat_map(|r| [r.at, r.to])
        .map(|p| (p.x / 256, p.y / 256))
        .collect();
    regions.sort_unstable();
    regions.dedup();
    let mut project = source::project_regions(&root, &regions)?;
    // Keep the Transition family in sync with the selected B3 region headers.
    let selected = |x: u16, y: u16, z: u8| {
        routes
            .iter()
            .flat_map(|r| [r.at, r.to])
            .any(|p| (p.x / 256, p.y / 256, -i16::from(p.floor)) == (x, y, i16::from(z)))
    };
    project.regions.retain(|raw| matches!(raw.get(5..10), Some(&[z,x,xx,y,yy]) if selected(u16::from_le_bytes([x,xx]),u16::from_le_bytes([y,yy]),z)));
    project
        .families
        .teleports
        .retain(|&(x, y, z), _| selected(x / 256, y / 256, z));
    let (registry, palette) = source::registry(&root, &project)?;
    let identity: bundle::Identity = serde_json::from_slice(&std::fs::read(
        root.join("content/world/pins/oteryn.identity.json"),
    )?)?;
    let pins = crate::map::BundlePins {
        digest: [0; 32],
        project_format_version: identity.project_format_version.clone(),
        world_schema_version: identity.world_schema_version.clone(),
        content_revision: identity.content_revision.clone(),
        production: false,
    };
    let compiled = compile::compile(
        &compile::Input {
            regions: &project.regions,
            palette: &palette,
            identity,
            world: source::world_extent(&root)?,
            build_class: bundle::BuildClass::NonProduction,
            draft_areas: project::draft_areas(&project.index)?,
            families: &project.families,
        },
        &registry,
    )?;
    let pins = crate::map::BundlePins {
        digest: compiled.digest,
        ..pins
    };
    let base = crate::map::load(&compiled.bytes, &pins).map_err(debug)?;
    let world = crate::map::boot::boot(
        &compiled.bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start,
        },
        crate::foundation::WorldId::decode(&id(42)).map_err(debug)?,
        crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
        |key| crate::map::boot::native_item_definition(Some(native), key),
    )
    .map_err(debug)?;
    Ok(world)
}

async fn journey(h: &Harness) -> TestResult {
    let routes = routes()?;
    let start = routes
        .iter()
        .find(|r| r.row.minimum_level.is_some())
        .ok_or("level gate")?
        .to;
    let fresh = prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, content_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("native generation")?;
    let native = generation.native_gameplay().ok_or("native items")?;
    let world = world(&routes, tile(start), native)?;
    let cells = world
        .movement_cells(content_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = content_pin.frame_binding().digest();
    let start = local(start);
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.admitted.runtime_actor = Some(deps.actor);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    super::tutorial_vitals_fixture::publish_native_activation(h, &content_pin).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(
        load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    ));
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("current quest fence")?;
    deps.bind_lease(fence.item_fence()).await?;
    admitted.item_fence = Some(fence.item_fence());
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
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                4,
                6,
                11,
                13,
                15,
                16,
                18,
                oteryn_protocol_oteryn::world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1,
            ],
        )
        .ok_or("USE capabilities")?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Walker", owner.owner_now());
    let before = ledger(h).await?;
    let mut replay = false;
    let mut failures = Vec::new();
    let mut reached = 0;
    for route in &routes {
        match travel(&mut owner, &mut admitted, route, &mut replay).await {
            Ok(true) => reached += 1,
            Ok(false) => eprintln!("map gap {}", route.row.key),
            Err(error) => {
                eprintln!("failure {}: {error}", route.row.key);
                failures.push(format!("{}: {error}", route.row.key));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    assert!(replay);
    assert_eq!(before, ledger(h).await?);
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(receipts, 0);
    eprintln!(
        "{reached} landings verified across {} passages",
        routes.len()
    );
    Ok(())
}

async fn travel(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    r: &Passage,
    replay: &mut bool,
) -> TestResult<bool> {
    let actor = player.runtime_actor.ok_or("actor")?;
    let p = r.at;
    let here = position(owner, actor).await?;
    let mut options = [
        (Position { x: p.x - 1, ..p }, StepDirection::East),
        (Position { x: p.x + 1, ..p }, StepDirection::West),
        (Position { y: p.y + 1, ..p }, StepDirection::North),
        (Position { y: p.y - 1, ..p }, StepDirection::South),
        (
            Position {
                x: p.x - 1,
                y: p.y - 1,
                ..p
            },
            StepDirection::SouthEast,
        ),
        (
            Position {
                x: p.x + 1,
                y: p.y - 1,
                ..p
            },
            StepDirection::SouthWest,
        ),
        (
            Position {
                x: p.x - 1,
                y: p.y + 1,
                ..p
            },
            StepDirection::NorthEast,
        ),
        (
            Position {
                x: p.x + 1,
                y: p.y + 1,
                ..p
            },
            StepDirection::NorthWest,
        ),
        // Some trapdoors can only be used standing on the object.
        (p, StepDirection::North),
    ];
    options.sort_by_key(|(a, _)| local(*a) != here);
    let approach = options.into_iter().find(|(a, _)| {
        walkable(owner, *a)
            && (*a != p || r.row.trigger == Trigger::Use)
            && (r.row.minimum_level.is_none() || a.y.abs_diff(r.to.y) > p.y.abs_diff(r.to.y))
    });
    // The source object exists, but there is no square in USE range on these floors.
    // Require the exact blocker until the map owner opens a path.
    let key = r.row.key.rsplit('/').next().ok_or("route key")?;
    if matches!(
        key,
        "cobra-bastion-down"
            | "feyrist-exit-25002-147"
            | "oramond-teleport-west-33607-31958-8"
            | "oramond-teleport-west-33610-31979-8"
            | "oramond-teleport-west-33621-31979-8"
    ) {
        assert_eq!(r.row.trigger, Trigger::Use);
        assert!(approach.is_none(), "{key} now has an approach");
        let source = crate::map::view::placement_key(tile(p), r.ordinal).ok_or("source")?;
        assert!(
            crate::gameplay_transport::quest_callbacks::matches(
                owner.bundle_map().ok_or("map")?,
                r.row,
                source
            ),
            "{key}"
        );
        return Ok(false);
    }
    let (from, dir) = approach.ok_or("no approach")?;
    if here != local(from) {
        relocate(owner, player, from).await?;
    }
    if let Some(min) = r.row.minimum_level {
        for level in [min - 1, min] {
            {
                let runtime = owner.runtime.lock().await;
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .get_mut(&runtime, actor, player.game_session_id)
                    .ok_or("player facts")?
                    .facts
                    .level = level;
            }
            if level < min {
                let command = player.continuity.next_command_id;
                step(owner, player, command, dir).await?;
                let returned = position(owner, actor).await?;
                if returned != local(from) {
                    return Err(format!(
                        "level {level} should return to {from:?}, reached {returned:?}"
                    )
                    .into());
                }
            }
        }
    }
    let command = player.continuity.next_command_id;
    match r.row.trigger {
        Trigger::StepIn => step(owner, player, command, dir).await?,
        Trigger::Use => {
            let target = object_target(owner, tile(p), r.ordinal)?;
            let used = use_target(owner, player, command, &target).await?;
            // Both objects resolve, but the strict landing proof sees blocked scenery.
            if matches!(
                key,
                "oramond-elevator-up" | "oramond-teleport-north-33574-31907-6"
            ) {
                assert_eq!(used, UseDisposition::NotPossible, "{key}");
                assert_eq!(position(owner, actor).await?, local(from), "{key}");
                return Ok(false);
            }
            if used != UseDisposition::Committed {
                return Err(format!("USE at {p:?} from {from:?}: {used:?}").into());
            }
            if !*replay && p.x.abs_diff(r.to.x) > 1 {
                assert_eq!(position(owner, actor).await?, local(r.to));
                let next = player.continuity.next_command_id;
                assert_eq!(
                    use_target(owner, player, next, &target).await?,
                    UseDisposition::StaleState
                );
                *replay = true;
            }
        }
        _ => return Err("unexpected passage trigger".into()),
    }
    let landed = position(owner, actor).await?;
    if landed != local(r.to) {
        return Err(format!("expected {:?} from {from:?}, reached {landed:?}", r.to).into());
    }
    Ok(true)
}

async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
    command: u64,
    dir: StepDirection,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDisposition, decode_step_result_profile,
        encode_step_intent,
    };
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("step clock")?;
    let result = super::quest_world_callbacks_fixtures::wire(
        owner,
        player,
        command,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(dir),
    )
    .await?;
    let disposition = decode_step_result_profile(&result, true, true)
        .map_err(debug)?
        .disposition;
    if disposition != StepDisposition::Moved {
        return Err(format!("STEP {dir:?} returned {disposition:?}").into());
    }
    Ok(())
}
