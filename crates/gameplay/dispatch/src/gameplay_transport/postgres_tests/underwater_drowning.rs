//! PAR-M10: underwater ground drowns on a real paced step, unless the head slot protects.
//!
//! Real activated content, a bundle row of underwater and dry ground, routed PostgreSQL
//! equipment custody and the production STEP, equipment-effects and condition owners.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::foundation::{ChannelContentPin, ExactActorRef, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::paced_movement::underwater_drown::is_environment_drown;
use crate::map::boot::{BootPins, boot};
use crate::map::overlay::TilePos;
use oteryn_gameplay_content::content::item_abilities::AbilitySuppression;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use oteryn_world_bundle::writer::*;
use std::time::Duration;

const DROME_DRUNK_KEY: &str = "drome.drunk";

enum SwimmingAppearanceCase {
    EnterAndExit,
    GhostEntry,
}

#[test]
fn fixm10_swimming_and_map_traps_postgres() -> TestResult {
    on_thread(|| {
        scenario(None, false)?;
        scenario_in_world(None, false, false, None, false, false, None)
    })
}

#[test]
fn jaw_trap_step_queues_on_busy_movement_policy() -> TestResult {
    on_thread(|| scenario_in_world(None, false, false, None, true, false, None))
}

#[test]
fn m10_swimming_spatial_wire_restores_original_outfit_postgres() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    on_thread(|| scenario_in_world(None, false, true, Some(SwimmingAppearanceCase::EnterAndExit), false, false, None))
}

#[test]
fn ghost_mode_denies_swimming_entry() -> TestResult {
    on_thread(|| scenario_in_world(None, false, true, Some(SwimmingAppearanceCase::GhostEntry), false, false, None))
}

#[test]
fn fixm10_swimming_quest_relocation_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    on_thread(|| {
        scenario(Some((0, 5, false)), false)?;
        scenario(Some((7, 4, false)), false)?;
        scenario(Some((6, 4, true)), false)
    })
}

#[test]
fn underwater_drowning_postgres_step_in_drowns_helmets_protect_step_out_removes() -> TestResult {
    on_thread(|| scenario(None, false))
}

#[test]
fn underwater_drowning_postgres_quest_relocation_enters_and_leaves_water() -> TestResult {
    on_thread(|| {
        scenario(Some((0, 2, false)), false)?;
        scenario(Some((3, 4, false)), false)
    })
}

#[test]
fn underwater_drowning_postgres_refused_quest_step_restores_water_state() -> TestResult {
    on_thread(|| {
        scenario(Some((2, 1, true)), false)?;
        scenario(Some((1, 2, true)), false)
    })
}

#[test]
fn underwater_drowning_postgres_portal_landings_enter_and_leave_water() -> TestResult {
    on_thread(|| scenario(None, true))
}

#[test]
fn troll_sabotage_dive_requires_head_slot_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    on_thread(|| scenario_in_world(None, false, true, None, false, false, Some("dive-north")))
}

#[test]
fn troll_sabotage_return_jump_requires_feet_slot_and_approach_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    on_thread(|| scenario_in_world(None, false, true, None, false, false, Some("jump-south")))
}

fn on_thread(scenario: fn() -> TestResult) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("underwater-drowning-postgres".into())
        .stack_size(256 << 20)
        .spawn(move || scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "underwater drowning PostgreSQL thread panicked")??;
    Ok(())
}

/// One row at native floor -7: dry ground, underwater ground, swimming ground and a spike trap.
fn underwater_row(portals: bool) -> TestResult<(Vec<u8>, crate::map::BundlePins)> {
    use oteryn_world_bundle::sector::{Attrs, Item, Tile};
    let ground = |key: &str, id| PaletteEntry {
        key: key.into(),
        family: Family::Terrain,
        id,
        terrain: Some(Terrain {
            kind: TerrainKind::Ground,
            walkable: Some(true),
            ground_speed: Some(150),
            blocks_projectile: None,
        }),
    };
    let item = |key: &str, id| PaletteEntry {
        key: key.into(),
        family: Family::Item,
        id,
        terrain: None,
    };
    let manifest = Manifest {
        subareas: Default::default(),
        format: FORMAT.into(),
        min_reader_version: VERSION,
        projection_class: "server".into(),
        compiler_version: "underwater-drowning-test".into(),
        build_class: BuildClass::Production,
        identity: Identity {
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "content-1".into(),
            ..Identity::default()
        },
        world: Extent {
            min_x: 0,
            min_y: 0,
            max_x: 32,
            max_y: 32,
            floors: vec![-7],
        },
        palette: vec![
            ground("oteryn:terrain.tibia.i100", 0),
            ground("oteryn:terrain.tibia.i5405", 1),
            ground("oteryn:terrain.tibia.i5406", 2),
            ground("oteryn:terrain.tibia.i629", 3),
            item("oteryn:item.tibia.i2145", 0),
            item("oteryn:item.tibia.i3482", 1),
            item("oteryn:item.tibia.i3944", 2),
            item("oteryn:item.tibia.i2147", 3),
            item("oteryn:item.tibia.i44529", 4),
            item("oteryn:item.tibia.i2146", 5),
            item("oteryn:item.tibia.i2148", 6),
            item("oteryn:item.tibia.i3481", 7),
            item("oteryn:item.tibia.i3945", 8),
            item("oteryn:item.tibia.i44530", 9),
        ],
        draft_areas: vec![],
        skipped_provisional_keys: vec![],
        dropped_teleports: vec![],
        spawns: Default::default(),
        npcs: Default::default(),
    };
    let tile = |x, palette, trap: bool| Tile {
        x,
        y: 0,
        flags: if x == 10 { 1 } else { 0 },
        house: 0,
        zones: vec![],
        items: [
            Some(Item {
                palette,
                depth: 0,
                attrs: Attrs {
                    teleport: if portals {
                        match x {
                            0 => Some((2, 0, (-7_i8).to_ne_bytes()[0])),
                            4 => Some((1, 0, (-7_i8).to_ne_bytes()[0])),
                            _ => None,
                        }
                    } else {
                        None
                    },
                    ..Attrs::default()
                },
            }),
            trap.then_some(Item {
                palette: match x {
                    8 | 11 => 5,
                    9 => 6,
                    12 => 7,
                    13 => 8,
                    _ => 4,
                },
                depth: 0,
                attrs: Attrs::default(),
            }),
            (x == 11).then_some(Item {
                palette: 5,
                depth: 0,
                attrs: Attrs::default(),
            }),
        ]
        .into_iter()
        .flatten()
        .collect(),
    };
    let bytes = write(
        &manifest,
        &[Sector {
            floor: -7,
            sx: 0,
            sy: 0,
            tiles: vec![
                tile(0, 0, false),
                tile(1, 0, false),
                tile(2, 1, false),
                tile(3, 2, false),
                tile(4, 0, false),
                tile(5, 3, false),
                tile(6, 0, true),
                tile(7, 3, false),
                tile(8, 3, true),
                tile(9, 0, true),
                tile(10, 0, true),
                tile(11, 0, true),
                tile(12, 0, true),
                tile(13, 0, true),
                tile(14, 0, false),
            ],
        }],
        &Default::default(),
    )
    .map_err(debug)?;
    let digest = oteryn_world_bundle::bundle::read(&bytes)
        .map_err(debug)?
        .digest;
    Ok((
        bytes,
        crate::map::BundlePins {
            digest,
            project_format_version: "OTERYN_WORLD_PROJECT/v2".into(),
            world_schema_version: "world-schema-1".into(),
            content_revision: "content-1".into(),
            production: false,
        },
    ))
}

async fn drowning(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult<bool> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let state = states.get(&runtime, actor, session).ok_or("spell state")?;
    Ok(state
        .owned_conditions()
        .instances()
        .iter()
        .any(|instance| is_environment_drown(instance.provenance())))
}

/// One production paced step and its callbacks, then advance past the pacing window.
async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    mover: (
        crate::gameplay_transport::connection::AdmittedSession,
        ExactActorRef,
        GameSessionId,
    ),
    direction: StepDirection,
    x: i32,
) -> TestResult {
    let (admitted, actor, session) = mover;
    assert_eq!(admitted.game_session_id, session);
    let step = crate::gameplay_transport::connection::regression_routed_step(
        owner, admitted, actor, direction,
    )
    .await?;
    assert_eq!(step.disposition, StepDisposition::Moved, "step to x {x}");
    // STEP can acknowledge the trigger tile while a relocation is still pending.
    let deadline = tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW;
    assert!(
        crate::gameplay_transport::within_operation(
            deadline,
            owner.settle_step_publications(actor, session),
        )
        .await?,
        "committed STEP publication settles at x {x}"
    );
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        MovementLocalPosition { x, y: 0, floor: 7 }
    );
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("clock")?;
    Ok(())
}

async fn assert_swimming_wire(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    case: SwimmingAppearanceCase,
) -> TestResult {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    use crate::gameplay_transport::connection::appearance_change::RegressionAppearanceWire;
    use crate::gameplay_transport::world_spatial::CAPABILITY_WORLD_SPATIAL_ENTITIES;
    use oteryn_protocol_oteryn::appearance::{CAPABILITY_APPEARANCE_V1, Look};

    let actor = admitted.runtime_actor.ok_or("swimming actor")?;
    let session = admitted.game_session_id;
    let offers = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    let mover = (admitted, actor, session);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        &offers,
        &[CAPABILITY_WORLD_SPATIAL_ENTITIES, CAPABILITY_APPEARANCE_V1],
    )
    .ok_or("swimming appearance capabilities")?;

    let (mut wire, entities, bindings) = RegressionAppearanceWire::initial(owner, admitted)
        .await
        .ok_or("initial spatial and appearance snapshots")?;
    let base = wire_outfit(actor, &entities, bindings)?;
    assert!(matches!(base.look, Look::Outfit { look_type, .. } if look_type != 267));
    step(owner, mover, StepDirection::West, 0).await?;
    let (entities, mut upserts) = wire
        .refresh(owner)
        .await
        .ok_or("dry-to-dry spatial delta")?;
    upserts.push(base.clone());
    assert_eq!(
        wire_outfit(actor, &entities, upserts)?.look,
        base.look,
        "dry-to-dry step"
    );
    for x in 1..=4 {
        step(owner, mover, StepDirection::East, x).await?;
    }
    if matches!(case, SwimmingAppearanceCase::GhostEntry) {
        let origin = {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .set_staff_visibility(actor, session, true, false)
                .map_err(debug)?;
            runtime.read_actor_position(actor).map_err(debug)?
        };
        let denied = crate::gameplay_transport::connection::regression_routed_step(
            owner,
            admitted,
            actor,
            StepDirection::East,
        )
        .await?;
        assert_eq!(denied.disposition, StepDisposition::Blocked);
        assert_eq!(
            owner.states.tutorial_sessions.take(session),
            Some(
                oteryn_protocol_oteryn::tutorial_notices::TutorialNotice::StatusText(
                    "You cannot enter the water while in ghost mode.".into(),
                )
            )
        );
        assert_eq!(
            owner.runtime.lock().await.read_actor_position(actor).map_err(debug)?,
            origin
        );
        let (entities, mut upserts) = wire
            .refresh(owner)
            .await
            .ok_or("ghost step spatial delta")?;
        upserts.push(base.clone());
        assert_eq!(wire_outfit(actor, &entities, upserts)?.look, base.look);
        owner
            .runtime
            .lock()
            .await
            .set_staff_visibility(actor, session, false, false)
            .map_err(debug)?;
    }
    step(owner, mover, StepDirection::East, 5).await?;
    let (entities, upserts) = wire
        .refresh(owner)
        .await
        .ok_or("swim entry spatial delta")?;
    let swimming = wire_outfit(actor, &entities, upserts)?;
    assert_eq!(swimming.appearance_ref, base.appearance_ref);
    assert_eq!(
        swimming.look,
        Look::Outfit {
            look_type: 267,
            colours: [0; 4],
            addons: 0
        },
        "entry into swim water",
    );
    step(owner, mover, StepDirection::West, 4).await?;
    let (entities, upserts) = wire.refresh(owner).await.ok_or("swim exit spatial delta")?;
    let restored = wire_outfit(actor, &entities, upserts)?;
    assert_eq!(restored.appearance_ref, base.appearance_ref);
    assert_eq!(restored.look, base.look, "exit to dry ground");
    Ok(())
}

fn wire_outfit(
    actor: ExactActorRef,
    entities: &[crate::gameplay_transport::world_spatial::WorldSpatialEntity],
    bindings: Vec<oteryn_protocol_oteryn::appearance::Binding>,
) -> TestResult<oteryn_protocol_oteryn::appearance::Binding> {
    use crate::gameplay_transport::world_spatial::EntityDetail;

    let entity = entities
        .iter()
        .find(|entity| {
            entity.entity.identity == actor.placement_identity()
                && entity.entity.generation == actor.actor_local_generation()
        })
        .ok_or("swimming actor missing from spatial update")?;
    let (EntityDetail::Actor { appearance_ref, .. }
    | EntityDetail::ActorWithIcons { appearance_ref, .. }) = entity.detail
    else {
        return Err("swimming actor has no appearance reference".into());
    };
    bindings
        .into_iter()
        .find(|binding| binding.entity == entity.entity && binding.appearance_ref == appearance_ref)
        .ok_or_else(|| "swimming actor has no matching wire appearance binding".into())
}

/// Reads the persisted equipment through the production admission owner and installs its
/// effects. `diving_helmet` adds the `SUPPRESS_DROWN` suppression that the same read yields for
/// a worn Item with that modifier (`equipment_effects_owner_uses_primary_slot_and_extra_never_
/// suppresses`): the three diving helmets are not yet native item policies, so no character
/// can hold one in this content.
async fn install(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    diving_helmet: bool,
) -> TestResult {
    let mut effects = owner
        .read_admission_effects(session)
        .await
        .map_err(|_| "admission effects")?
        .ok_or("effects")?;
    assert!(effects.0.suppressions.is_empty(), "the head slot is empty");
    if diving_helmet {
        effects.0.suppressions.insert(AbilitySuppression::Drown);
    }
    let runtime = owner.runtime.lock().await;
    owner
        .install_admission_suppressions(&runtime, actor, session, Some(effects))
        .await
        .ok_or("install")?;
    Ok(())
}

fn scenario(callback: Option<(u16, u16, bool)>, portals: bool) -> TestResult {
    scenario_in_world(callback, portals, true, None, false, false, None)
}

#[test]
fn underwater_postgres_first_entry_rebuilds_drowning_on_the_saved_cell() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    on_thread(|| scenario_in_world(None, false, true, None, false, true, None))
}

fn scenario_in_world(
    callback: Option<(u16, u16, bool)>,
    portals: bool,
    optional: bool,
    appearance_case: Option<SwimmingAppearanceCase>,
    busy_jaw: bool,
    saved_underwater: bool,
    step_callback: Option<&str>,
) -> TestResult {
    let started = std::time::Instant::now();
    let result = run(async |admin| {
        reset();
        let h = if appearance_case.is_some() {
            Harness::create_appearance(admin, "underwater_drown").await?
        } else {
            Harness::create_with_admission_seed(admin, "underwater_drown", true, false).await?
        };
        eprintln!(
            "POSTGRES_STARTED PAR-M10 callback={callback:?} portals={portals} optional={optional}"
        );
        let entry = prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = if appearance_case.is_some() {
            use crate::content::native_gameplay::test_support::cosmetics_fixture::{
                activated_with_optional_cosmetics, cosmetics_test_packet,
            };
            let mut packet = cosmetics_test_packet();
            packet["authoring"]["document"]["content_revision"] = "content-1".into();
            activated_with_optional_cosmetics(world, None, Some(&serde_json::to_vec(&packet)?))
        } else {
            activated_with_loot_tables(world, None)
        };
        let active = controller.active().ok_or("active")?;
        // Activated content digests (custody reads pin them), the test row's map binding.
        let channel = Dependencies::new()?.admitted.channel_id;
        let (bytes, pins) = underwater_row(portals)?;
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let map = boot(
            &bytes,
            &BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: TilePos {
                    x: 1,
                    y: 0,
                    floor: -7,
                },
            },
            world,
            channel,
            |key| {
                let ids = [2145, 3482, 3944, 2147, 44529, 2146, 2148, 3481, 3945, 44530];
                let index = ids
                    .iter()
                    .position(|id| key == format!("oteryn:item.tibia.i{id}"))?;
                Some(crate::map::facts::ItemDefinition {
                    reference: std::num::NonZeroU32::new(index as u32 + 1)?,
                    solid: Some(false),
                    blocks_projectile: false,
                    pickupable: false,
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let channel_pin = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            map.frame_binding_digest(world),
            map.map_revision_digest(),
            (1, 0, 7),
        );
        let mut deps = Dependencies::with_content(
            channel_pin,
            crate::content::qualify_native_entry_room(world).map_err(debug)?,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        assert_eq!(deps.admitted.channel_id, channel);
        // The activated room scopes the cells to the activated content digest.
        let cells = map
            .movement_cells(pin.qualified_room().movement_cells())
            .map_err(debug)?;
        deps.combat_room = Some(
            pin.qualified_room()
                .bundle_view(
                    cells.clone(),
                    map.frame_binding_digest(world),
                    map.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: 1,
                        y: 0,
                        floor: 7,
                    },
                )
                .ok_or("qualified underwater bundle room")?,
        );
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        if !saved_underwater { super::initialize_positioned_actor_with_lease(&owner, &deps).await?; }
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(active.identity().server_artifact_digest().as_slice()).bind(active.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
            .bind(id(42).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',$2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'fixm10-fixture')")
            .bind(id(42).as_slice()).bind(if optional { 1_i16 } else { 2_i16 }).execute(&h.pool).await?;
        let (actor, session) = (deps.actor, deps.admitted.game_session_id);
        if saved_underwater {
            sqlx::query(
                "INSERT INTO game_character_last_positions
                    (character_id,world_id,tile_x,tile_y,tile_floor,coordinate_frame_digest,
                     map_revision_digest,server_artifact_digest,character_lease_generation,write_sequence)
                 SELECT character_id,world_id,2,0,7,$2,$3,$4,character_lease_generation-1,1
                 FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid",
            )
            .bind(session.as_bytes().as_slice())
            .bind(map.frame_binding_digest(world).as_slice())
            .bind(map.map_revision_digest().as_slice())
            .bind(active.identity().server_artifact_digest().as_slice())
            .execute(&h.pool)
            .await?;
            let (outcome, _, _) = Box::pin(owner.initialize_first_entry(
                &entry, session, entry.operation().authorization.transport, actor,
            )).await;
            assert_eq!(
                outcome, crate::gameplay_transport::connection::FirstEntryOutcome::Positioned,
            );
            assert_eq!(
                deps.runtime.lock().await.read_actor_position(actor).map_err(debug)?.position(),
                MovementLocalPosition { x: 2, y: 0, floor: 7 },
            );
            assert!(drowning(&owner, actor, session).await?, "first entry must reapply the tile's drowning");
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let mover = (deps.admitted, actor, session);
        if let Some(callback) = step_callback {
            install(&owner, actor, session, false).await?;
            troll_sabotage_steps::exercise(&mut owner, &h, mover, callback).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if let Some(case) = appearance_case {
            assert_swimming_wire(&mut owner, deps.admitted, case).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if portals {
            install(&owner, actor, session, false).await?;
            step(&mut owner, mover, StepDirection::West, 2).await?;
            assert!(
                drowning(&owner, actor, session).await?,
                "dry portal lands underwater"
            );
            step(&mut owner, mover, StepDirection::East, 3).await?;
            step(&mut owner, mover, StepDirection::East, 1).await?;
            assert!(
                !drowning(&owner, actor, session).await?,
                "wet actor lands on dry ground"
            );
            return Ok(());
        }
        if let Some((trigger, destination, refused)) = callback {
            use oteryn_gameplay_quests::quest::world_callbacks::{
                Callback, Position, Selector, Storage, Trigger,
            };
            let position = |x| Position { x, y: 0, floor: -7 };
            // The production callback selector and movement proof operate on real bundle
            // ground. An unknown storage track refuses before any callback mutation.
            let fixture = Callback {
                step_requirements: None,
                track_initials: Default::default(),
                required_completed_quests: Vec::new(),
                admission: None,
                requires_premium: false,
                state_operations: Vec::new(),
                world_change: None,
                actor_kind: Default::default(),
                opening_only: false,
                requires_world_admission: false,
                key: "fixture:underwater-callback".into(),
                quest: "fixture:underwater".into(),
                trigger: Trigger::StepIn,
                use_range: 1,
                disguise: None,
                selector: Selector {
                    target_definition: None,
                    position_aliases: Vec::new(),
                    native: None,
                    ordinal: None,
                    position: Some(position(trigger)),
                    unique: None,
                    action: None,
                    appearance: None,
                },
                lever: None,
                reversible: false,
                passages: vec![],
                teleport: Some(position(destination)),
                facing: None,
                effects: Default::default(),
                state_ops: Vec::new(),
                world_requirements: vec![],
                remote_teleport: None,
                item_reward: None,
                reward_bundle: false,
                achievements: vec![],
                activation: None,
                completes: false,
                requirements: None,
                storage: if refused {
                    vec![Storage {
                        track: "fixture:unknown-track".into(),
                        minimum: 0,
                        maximum: 0,
                        set: 1,
                        set_if: None,
                        preserve: false,
                        increment: false,
                        at_least: false,
                        read_only: false,
                        add: None,
                    }]
                } else {
                    vec![]
                },
                offerings: vec![],
                minimum_level: None,
                character_requirements: None,
                experience: None,
                premium_required: false,
                monk_reward: None,
                present: Vec::new(),
                required_travel: Vec::new(),
                item_on_target: None,
                return_on_failure: refused,
                failure_teleport: None,
                failure_message: None,
                success_message: None,
                native_rule: None,
                sources: vec![],
            };
            install(&owner, actor, session, false).await?;
            // Outward callbacks and returns into water start from a real wet step.
            if trigger == 3 || (trigger == 1 && refused) {
                step(&mut owner, mover, StepDirection::East, 2).await?;
                assert!(drowning(&owner, actor, session).await?);
            }
            if trigger >= 6 {
                for x in 2..trigger {
                    step(&mut owner, mover, StepDirection::East, i32::from(x)).await?;
                }
            }
            if destination == 5 {
                seed_swimming_conditions(&owner, actor, session, true).await?;
            }
            owner
                .states
                .quest_callbacks
                .fixture
                .set(vec![fixture])
                .map_err(|_| "callback fixture already installed")?;
            let direction = if trigger <= 1 {
                StepDirection::West
            } else {
                StepDirection::East
            };
            let final_x = if refused {
                if trigger >= 6 {
                    trigger - 1
                } else if trigger == 2 {
                    1
                } else {
                    2
                }
            } else {
                destination
            };
            step(&mut owner, mover, direction, i32::from(final_x)).await?;
            assert_eq!(
                drowning(&owner, actor, session).await?,
                final_x == 2,
                "callback trigger {trigger}, destination {destination}, refused {refused}"
            );
            {
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                let state = states.get(&runtime, actor, session).ok_or("spell state")?;
                assert_eq!(
                    state.owned_conditions().outfit_at(owner.owner_now().get()),
                    matches!(final_x, 5 | 7 | 8).then_some(267),
                    "quest swimming hook"
                );
                if final_x == 5 {
                    assert!(
                        !has_swimming_fixture_conditions(state),
                        "quest swimming cleanse"
                    );
                    assert_eq!(state.owned_invisible_at(owner.owner_now().get()), Ok(false));
                }
            }
            return Ok(());
        }
        assert_eq!(
            deps.runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            MovementLocalPosition {
                x: 1,
                y: 0,
                floor: 7
            }
        );
        // Unprotected: StepIn drowns, underwater to underwater keeps drowning, StepOut removes.
        install(&owner, actor, session, false).await?;
        assert!(!drowning(&owner, actor, session).await?);
        step(&mut owner, mover, StepDirection::East, 2).await?;
        assert!(
            drowning(&owner, actor, session).await?,
            "step into 5405 drowns"
        );
        step(&mut owner, mover, StepDirection::East, 3).await?;
        assert!(
            drowning(&owner, actor, session).await?,
            "5405 to 5406 keeps drowning"
        );
        step(&mut owner, mover, StepDirection::East, 4).await?;
        assert!(
            !drowning(&owner, actor, session).await?,
            "step out removes drown"
        );
        // A diving helmet's installed suppression refuses the StepIn drown.
        install(&owner, actor, session, true).await?;
        step(&mut owner, mover, StepDirection::West, 3).await?;
        assert!(
            !drowning(&owner, actor, session).await?,
            "diving helmet protects"
        );
        step(&mut owner, mover, StepDirection::West, 2).await?;
        assert!(!drowning(&owner, actor, session).await?, "still protected");
        // Taking it off restores the unprotected StepIn.
        install(&owner, actor, session, false).await?;
        step(&mut owner, mover, StepDirection::East, 3).await?;
        assert!(drowning(&owner, actor, session).await?, "unprotected again");
        step(&mut owner, mover, StepDirection::East, 4).await?;
        step(&mut owner, mover, StepDirection::East, 5).await?;
        let mut failures = Vec::new();
        let before_trap = {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let state = states.get(&runtime, actor, session).ok_or("spell state")?;
            assert_eq!(
                state.owned_conditions().outfit_at(owner.owner_now().get()),
                Some(267)
            );
            if !state.owned_conditions().instances().iter().any(|instance| {
                instance.definition().key() == "environment.swimming"
                    && instance.remaining_duration_ms(owner.owner_now().get()) == Some(-1)
            }) {
                failures.push("permanent outfit swimming.lua:3");
            }
            state.vitals().health
        };
        step(&mut owner, mover, StepDirection::East, 6).await?;
        {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let state = states.get(&runtime, actor, session).ok_or("spell state")?;
            assert!(state.vitals().health < before_trap, "trap applies damage");
            assert!(
                state
                    .owned_conditions()
                    .outfit_at(owner.owner_now().get())
                    .is_none()
            );
        }
        // trap.lua:35 transforms the map item; a private marker cannot prove this.
        let appearance = |x, ordinal| {
            use crate::map::view::MapFacts;
            let pos = TilePos { x, y: 0, floor: -7 };
            let tile = map.base().tile(x, 0, -7)?;
            let id = tile
                .ids()
                .iter()
                .zip(tile.depths())
                .filter(|(_, depth)| **depth == 0)
                .nth(usize::from(ordinal))
                .map(|(id, _)| *id)?;
            map.facts()
                .base_entry(pos, ordinal, id)
                .map(|item| item.appearance_id)
        };
        if appearance(6, 1) != Some(2146) {
            failures.push("shared map close trap.lua:35");
        }
        step(&mut owner, mover, StepDirection::East, 7).await?;
        if appearance(6, 1) != Some(2145) {
            failures.push("stepout reopen trap.lua:64");
        }
        seed_swimming_conditions(&owner, actor, session, false).await?;
        let before = health(&owner, actor, session).await?;
        if busy_jaw {
            use crate::gameplay_transport::connection::regression_routed_step;
            use crate::gameplay_transport::paced_movement::special_movement::SPECIAL_MOVEMENT_POLICY_CHECKOUT;
            use std::sync::Arc;
            use tokio::sync::Notify;

            assert_eq!(appearance(8, 1), Some(3482));
            let barrier = Arc::new((Notify::new(), Notify::new()));
            let operation = SPECIAL_MOVEMENT_POLICY_CHECKOUT.scope(Arc::clone(&barrier), async {
                Some(regression_routed_step(&owner, mover.0, actor, StepDirection::East).await)
            });
            let step = super::vertical_move_fixtures::queue_behind_busy_holder_then(
                &owner,
                &barrier,
                operation,
                0,
                async || {
                    assert_eq!(appearance(8, 1), Some(3482));
                    assert_eq!(health(&owner, actor, session).await?, before);
                    Ok(())
                },
            )
            .await?
            .ok_or("jaw trap STEP returned no result")??;
            assert_eq!(step.disposition, StepDisposition::Moved);
        } else {
            step(&mut owner, mover, StepDirection::East, 8).await?;
        }
        {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let state = states.get(&runtime, actor, session).ok_or("spell state")?;
            if has_swimming_fixture_conditions(state) {
                failures.push("swimming to swimming cleanse swimming.lua:32-36");
            }
        }
        if optional {
            if health(&owner, actor, session).await? != before || appearance(8, 1) != Some(3482) {
                failures.push("optional jaw immunity trap.lua:4,31-32");
            }
        } else {
            let damage = before.saturating_sub(health(&owner, actor, session).await?);
            if !(15..=30).contains(&damage) || appearance(8, 1) != Some(3481) {
                failures.push("open PvP jaw damage and close trap.lua:4,35,44");
            }
        }
        if busy_jaw {
            assert!(failures.is_empty(), "{failures:?}");
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let state = states
                .get_mut(&runtime, actor, session)
                .ok_or("spell state")?;
            state.install_equipped_element_protection(
                crate::content::ReferenceResistanceKind::Earth,
                Some(crate::content::ReferenceRationalPercent::new(100, 1).map_err(debug)?),
            );
        }
        let before = health(&owner, actor, session).await?;
        step(&mut owner, mover, StepDirection::East, 9).await?;
        if health(&owner, actor, session).await? != before || appearance(9, 1) != Some(3945) {
            failures.push("earth trap uses earth protection trap.lua:5");
        }
        step(&mut owner, mover, StepDirection::East, 10).await?;
        if !optional && appearance(8, 1) != Some(3481) {
            failures.push("jaw stays closed trap.lua:69");
        }
        if appearance(9, 1) != Some(3944) {
            failures.push("earth reopen trap.lua:69");
        }
        if health(&owner, actor, session).await? != before || appearance(10, 1) != Some(2145) {
            failures.push("PZ immunity trap.lua:23-24");
        }
        step(&mut owner, mover, StepDirection::East, 11).await?;
        if health(&owner, actor, session).await? != before
            || appearance(11, 1) != Some(3482)
            || appearance(11, 2) != Some(3482)
        {
            failures.push("multiple jaws suppress entry trap.lua:27-28");
        }
        // A blocked combat hit must still close/reopen every spike (trap.lua:35,44).
        {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            states
                .get_mut(&runtime, actor, session)
                .ok_or("spell state")?
                .install_equipped_element_protection(
                    crate::content::ReferenceResistanceKind::Physical,
                    Some(crate::content::ReferenceRationalPercent::new(100, 1).map_err(debug)?),
                );
        }
        for (x, closed, open) in [(12, 2148, 2147), (13, 44530, 44529)] {
            step(&mut owner, mover, StepDirection::East, x).await?;
            if appearance(x as u16, 1) != Some(closed) {
                failures.push("other spikes close trap.lua:3,7");
            }
            step(&mut owner, mover, StepDirection::East, x + 1).await?;
            if appearance(x as u16, 1) != Some(open) {
                failures.push("other spikes reopen trap.lua:69");
            }
            if x == 12 {
                step(&mut owner, mover, StepDirection::West, 12).await?;
            }
        }
        // A lethal trap must use the existing hit/death owner, not just assign zero HP.
        {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let state = states
                .get_mut(&runtime, actor, session)
                .ok_or("spell state")?;
            state.install_equipped_element_protection(
                crate::content::ReferenceResistanceKind::Physical,
                None,
            );
            let (healed, _) = state.after_health_gain(u64::MAX).ok_or("restore health")?;
            let (low, _) = crate::spell::actor_conditions::stage_creature_hit(
                &healed,
                healed.vitals().health.saturating_sub(10),
                owner.owner_now().get(),
            )
            .map_err(debug)?;
            *state = low;
        }
        step(&mut owner, mover, StepDirection::West, 13).await?;
        {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            if states
                .get(&runtime, actor, session)
                .ok_or("spell state")?
                .vitals()
                .health
                != 0
                || !states.is_dead(actor)
            {
                failures.push("lethal trap must record death through existing damage owner");
            }
        }
        assert!(failures.is_empty(), "FIXM10 regressions: {failures:?}");
        Ok(())
    });
    eprintln!(
        "POSTGRES_FINISHED PAR-M10 callback={callback:?} portals={portals} optional={optional} duration={:.3}s",
        started.elapsed().as_secs_f64()
    );
    result
}

async fn health(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult<u32> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    Ok(states
        .get(&runtime, actor, session)
        .ok_or("spell state")?
        .vitals()
        .health)
}

fn has_swimming_fixture_conditions(state: &crate::spell::cast::PlayerSpellState) -> bool {
    state.owned_conditions().instances().iter().any(|instance| {
        let key = instance.definition().key();
        key == DROME_DRUNK_KEY || key.starts_with("fixture.harm")
    })
}

async fn seed_swimming_conditions(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    invisible: bool,
) -> TestResult {
    use oteryn_gameplay_domain::domain::condition::{ConditionValues, DotElement, StatusKind};
    use oteryn_gameplay_foundation::foundation::condition::{
        ApplicationFacts, ConditionDefinition, ConditionSourceKind,
    };
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    // Keep Drunk active for the cleanse while pinning its steering roll for this fixture.
    states.drunk_seed_fixture = Some([0; 32]);
    let state = states
        .get_mut(&runtime, actor, session)
        .ok_or("spell state")?;
    if let Some((healed, _)) = state.after_health_gain(u64::MAX) {
        *state = healed;
    }
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    let facts = ApplicationFacts {
        now: owner.owner_now().get(),
        base_speed: 100,
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: true,
        decision_root: &root,
        occurrence: DecisionOccurrenceId::from_bytes([77; 16]),
    };
    let mut values = vec![
        ConditionValues::TimedStatus {
            kind: StatusKind::Drunk,
            duration_ms: 60000,
        },
        ConditionValues::Speed {
            paralysis: true,
            range: oteryn_gameplay_domain::domain::condition::SpeedRange {
                a_min: 0,
                b_min: -10000,
                a_max: 0,
                b_max: -10000,
            },
            duration_ms: 60000,
        },
    ];
    if invisible {
        values.push(ConditionValues::Invisible { duration_ms: 60000 });
        let item = id(99);
        let now_ms = facts.now / 1_000;
        state.install_equipped_wear(vec![crate::spell::cast::EquippedWear::new(
            item,
            now_ms,
            now_ms + 60_000,
            std::sync::Arc::default(),
        )]);
        state.install_equipped_invisibility(vec![item]);
        assert!(state.equipped_invisible(facts.now));
    }
    for element in [
        DotElement::Poison,
        DotElement::Fire,
        DotElement::Energy,
        DotElement::Bleeding,
        DotElement::Drown,
        DotElement::Freezing,
        DotElement::Dazzled,
        DotElement::Cursed,
    ] {
        values.push(ConditionValues::DamageOverTime {
            element,
            total_min: 100,
            total_max: 100,
            per_tick: 1,
            interval_ms: 60000,
            delayed: true,
        });
    }
    for (index, value) in values.into_iter().enumerate() {
        // The retained Drome status is still Drunk for the swimming cleanse,
        // but it only steers in the arena. Both scenarios need an exact STEP.
        let key = match value {
            ConditionValues::TimedStatus {
                kind: StatusKind::Drunk,
                ..
            } => DROME_DRUNK_KEY.to_owned(),
            _ => format!("fixture.harm{index}"),
        };
        let definition = ConditionDefinition::new(&key, 1, value).ok_or("condition definition")?;
        state
            .conditions
            .apply(
                &definition,
                Some("fixture:swim".to_owned()),
                ConditionSourceKind::Field,
                &[],
                &facts,
            )
            .map_err(debug)?;
    }
    Ok(())
}

#[test]
fn m10_move_yellow_pillow_postgres_real_dispatch() -> TestResult {
    on_thread(|| {
        let started = std::time::Instant::now();
        let result = run(async |admin| {
            reset();
            let h =
                Harness::create_with_admission_seed(admin, "m10_move_pillow", true, false).await?;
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
            // Activated content digests (custody reads pin them), the test row's map binding.
            let channel = Dependencies::new()?.admitted.channel_id;
            let (bytes, mut pins) = underwater_row(false)?;
            let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
            bundle.manifest.palette[4].key = "oteryn:item.tibia.i2397".into();
            let coin_palette = u32::try_from(bundle.manifest.palette.len())?;
            bundle.manifest.palette.push(PaletteEntry {
                key: "oteryn:item.tibia.i3031".into(),
                family: Family::Item,
                id: 10,
                terrain: None,
            });
            // A pickupable stack makes spell metadata unknown without blocking
            // the ordinary routed STEP onto the pillow.
            bundle.sectors[0]
                .tiles
                .iter_mut()
                .find(|tile| tile.x == 2)
                .ok_or("tile")?
                .items = vec![
                oteryn_world_bundle::sector::Item {
                    palette: 0,
                    depth: 0,
                    attrs: Default::default(),
                },
                oteryn_world_bundle::sector::Item {
                    palette: 4,
                    depth: 0,
                    attrs: Default::default(),
                },
                oteryn_world_bundle::sector::Item {
                    palette: coin_palette,
                    depth: 0,
                    attrs: Default::default(),
                },
            ];
            let bytes =
                write(&bundle.manifest, &bundle.sectors, &Default::default()).map_err(debug)?;
            pins.digest = oteryn_world_bundle::bundle::read(&bytes)
                .map_err(debug)?
                .digest;
            let base = crate::map::load(&bytes, &pins).map_err(debug)?;
            let map = boot(
                &bytes,
                &BootPins {
                    map_revision: crate::map::overlay::map_revision(&base),
                    bundle: pins,
                    start: TilePos {
                        x: 1,
                        y: 0,
                        floor: -7,
                    },
                },
                world,
                channel,
                |key| {
                    let ids = [
                        2397, 3482, 3944, 2147, 44529, 2146, 2148, 3481, 3945, 44530, 3031,
                    ];
                    let index = ids
                        .iter()
                        .position(|id| key == format!("oteryn:item.tibia.i{id}"))?;
                    Some(crate::map::facts::ItemDefinition {
                        reference: std::num::NonZeroU32::new(index as u32 + 1)?,
                        solid: Some(false),
                        blocks_projectile: false,
                        pickupable: key == "oteryn:item.tibia.i3031",
                        door: false,
                    })
                },
            )
            .map_err(debug)?;
            let channel_pin = ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                map.frame_binding_digest(world),
                map.map_revision_digest(),
                (1, 0, 7),
            );
            let mut deps = Dependencies::with_content(
                channel_pin,
                crate::content::qualify_native_entry_room(world).map_err(debug)?,
                crate::spell::cast::v1_spell_book().map_err(debug)?,
            )?;
            assert_eq!(deps.admitted.channel_id, channel);
            // The activated room scopes the cells to the activated content digest.
            let cells = map
                .movement_cells(pin.qualified_room().movement_cells())
                .map_err(debug)?;
            assert_eq!(
                cells.spell_tiles().lookup(
                    cells.scope(),
                    crate::content::LogicalCell { x: 2, y: 0, z: 7 },
                ),
                Err(crate::content::SpellTileLookupError::Unknown),
                "the pickupable destination has no fabricated spell metadata"
            );
            deps.combat_room = Some(
                pin.qualified_room()
                    .bundle_view(
                        cells.clone(),
                        map.frame_binding_digest(world),
                        map.map_revision_digest(),
                        crate::content::NativeEntryStart {
                            x: 1,
                            y: 0,
                            floor: 7,
                        },
                    )
                    .ok_or("qualified underwater bundle room")?,
            );
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            owner.movement_cells = (&cells).into();
            super::initialize_positioned_actor_with_lease(&owner, &deps).await?;
            sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(active.identity().server_artifact_digest().as_slice()).bind(active.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
            .bind(id(42).as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',$2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'fixm10-fixture')")
            .bind(id(42).as_slice()).bind(1_i16).execute(&h.pool).await?;
            let mover = (deps.admitted, deps.actor, deps.admitted.game_session_id);
            step(&mut owner, mover, StepDirection::East, 2).await?;
            let bundle = owner.bundle_map().ok_or("bundle")?;
            let speech = bundle.facts.movement_speech_since(0);
            assert_eq!(speech.len(), 1);
            assert_eq!(
                (
                    speech[0].1.speaker,
                    speech[0].1.text.clone(),
                    speech[0].1.talk_type
                ),
                (deps.actor, "Faaart!".to_owned(), 36)
            );
            assert_eq!(
                bundle
                    .facts
                    .movement_effects_since(0)
                    .iter()
                    .map(|(_, _, effect)| *effect)
                    .collect::<Vec<_>>(),
                vec![3],
                "committed routed player STEP emits pillow poff"
            );
            {
                use crate::durability::native_map_items_abi::{
                    NativeMapInitializationProof, NativeMapItemPlacement, NativeMapOwnerBinding,
                    map_initializer_seal,
                };
                // Persistence fixture only: the real initializer owns this field
                // and its receipt. This grants no tile or movement qualification.
                struct FieldFixture {
                    binding: NativeMapOwnerBinding,
                    placements: Vec<NativeMapItemPlacement>,
                }
                impl map_initializer_seal::Sealed for FieldFixture {}
                impl NativeMapInitializationProof for FieldFixture {
                    fn current_binding(&self) -> Result<NativeMapOwnerBinding, &'static str> {
                        Ok(self.binding.clone())
                    }
                    fn placements(&self) -> &[NativeMapItemPlacement] {
                        &self.placements
                    }
                }
                step(&mut owner, mover, StepDirection::West, 1).await?;
                let native = active.native_gameplay().ok_or("native field policy")?;
                let policy = native
                    .item_policy("oteryn:item.tibia.i2126", "definition-r1")
                    .ok_or("energy field policy")?;
                assert!(matches!(
                    &policy.record().semantics.classification,
                    crate::content::ReferenceItemField::Known(classification)
                        if matches!(classification.item_type,
                            crate::content::ReferenceItemField::Known(crate::content::ReferenceItemType::MagicField))
                ));
                let (binding, target, before) = {
                    let runtime = deps.runtime.lock().await;
                    let room = deps.combat_room.as_ref().ok_or("bundle room")?;
                    let binding = NativeMapOwnerBinding {
                        world,
                        channel,
                        scope_generation: runtime.binding().scope_generation().get(),
                        content_digest: runtime.content_pin().server_artifact_digest(),
                        map_digest: room.map_revision_digest(),
                        frame_digest: room.frame_binding().digest(),
                    };
                    let target = crate::durability::native_world_items::SpellGroundTarget::for_native_tile_read(
                        room, &runtime, MovementLocalPosition { x: 2, y: 0, floor: 7 },
                    )?;
                    (
                        binding,
                        target,
                        runtime.read_actor_position(deps.actor).map_err(debug)?,
                    )
                };
                let proof = FieldFixture {
                    binding,
                    placements: vec![NativeMapItemPlacement {
                        placement_key: "fixture:unknown-tile-energy-field".into(),
                        definition: crate::durability::item_mint::TypedDefinitionRef {
                            family: "Item".into(),
                            production_key: "oteryn:item.tibia.i2126".into(),
                            revision_ref: "definition-r1".into(),
                        },
                        quantity: 1,
                        ground: target.placement(b"fixture:unknown-tile-field".to_vec()),
                        source_binding: br#"{"fixture":"unknown-tile-energy-field"}"#.to_vec(),
                        source_attributes: serde_json::json!({}),
                        blocks_movement: false,
                        blocks_projectile: false,
                        immovable_block_solid: false,
                        owner_kind: None,
                    }],
                };
                let permit = owner.optional_spell_lane_permit().await.ok_or("field lane")?;
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
                    .execute(&mut *tx)
                    .await?;
                let minted = crate::durability::native_map_items::initialize_in_transaction(
                    &mut tx, &permit, &h.root, &authority, &h.node, &proof,
                )
                .await
                .map_err(debug)?;
                assert_eq!(
                    minted.len(),
                    1,
                    "the rejected step must encounter a real field"
                );
                let scope = crate::foundation::RuntimeScopeRefV1::channel(world, channel);
                let current = crate::durability::spell_item_transaction::assert_spell_item_scope_in_transaction(
                    &mut tx, &permit, &h.root, &authority, &h.node, scope,
                    proof.binding.scope_generation,
                ).await.map_err(debug)?;
                let read = crate::durability::spell_item_transaction::read_qualification_scope_tile_in_transaction(
                    &mut tx, &current, &target,
                ).await.map_err(debug)?;
                assert_eq!(read.items.len(), 1);
                assert_eq!(read.items[0].item_instance_id, minted[0].item_instance_id);
                assert!(read.items[0].native_map_origin);
                tx.commit().await?;
                drop(permit);
                let before_state = {
                    let runtime = deps.runtime.lock().await;
                    owner
                        .states
                        .spell_states
                        .lock()
                        .await
                        .get(&runtime, deps.actor, deps.admitted.game_session_id)
                        .cloned()
                };
                assert!(before_state.is_some());
                let rejected = crate::gameplay_transport::connection::regression_routed_step(
                    &owner,
                    deps.admitted,
                    deps.actor,
                    StepDirection::East,
                )
                .await?;
                assert_eq!(
                    rejected.disposition,
                    StepDisposition::Rejected,
                    "a real field still requires positively qualified tile metadata"
                );
                let runtime = deps.runtime.lock().await;
                assert_eq!(
                    runtime.read_actor_position(deps.actor).map_err(debug)?,
                    before
                );
                assert!(
                    owner.states.spell_states.lock().await.get(
                        &runtime,
                        deps.actor,
                        deps.admitted.game_session_id
                    ) == before_state.as_ref()
                );
            }
            Ok(())
        });
        eprintln!(
            "M10_MOVE_PILLOW_POSTGRES duration={:.3}s result={}",
            started.elapsed().as_secs_f64(),
            if result.is_ok() { "GREEN" } else { "RED" }
        );
        result
    })
}

mod troll_sabotage_steps {
    use super::*;
    use crate::gameplay_transport::connection::AdmittedSession;
    use oteryn_gameplay_quests::quest::world_callbacks::{self, Position, StepEquipmentSlot};
    use oteryn_protocol_oteryn::world_spatial::StepDirection;

    pub(super) async fn exercise(
        owner: &mut ComposedFreshAdmission<'_, '_, '_>,
        h: &Harness,
        mover: (AdmittedSession, ExactActorRef, GameSessionId),
        suffix: &str,
    ) -> TestResult {
        let mut callback = world_callbacks::load()?
            .into_iter()
            .find(|callback| {
                callback.key == format!("oteryn:quest-callback/troll-sabotage/{suffix}")
            })
            .ok_or("published Troll Sabotage callback")?;
        let at = |x| Position { x, y: 0, floor: -7 };
        callback.selector.native = None;
        callback.selector.position = Some(at(2));
        callback.teleport = Some(at(4));
        callback.effects = Default::default();
        let guard = callback
            .step_requirements
            .as_mut()
            .ok_or("step requirements")?;
        let directional = !guard.previous_positions.is_empty();
        if directional {
            guard.previous_positions = vec![at(1)];
        }
        let equipment = guard.equipped.as_ref().ok_or("equipped requirement")?;
        let item = equipment
            .items
            .first()
            .ok_or("accepted equipped item")?
            .clone();
        let (slot, wrong_slot) = match equipment.slot {
            StepEquipmentSlot::Head => (1_i16, 4_i16),
            StepEquipmentSlot::Feet => (4_i16, 1_i16),
            _ => return Err("unexpected Troll Sabotage equipment slot".into()),
        };
        owner
            .states
            .quest_callbacks
            .fixture
            .set(vec![callback])
            .map_err(|_| "callback fixture already installed")?;

        step(owner, mover, StepDirection::East, 1).await?;
        let mut tx = h.pool.begin().await?;
        // Fixture custody only. STEP reads it through the live equipment fence.
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',1,1,encode($1,'hex')::uuid)")
            .bind(id(112).as_slice()).bind(id(42).as_slice()).bind(&item).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($4,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(wrong_slot).bind(id(112).as_slice())
            .execute(&mut *tx).await?;
        tx.commit().await?;
        step(owner, mover, StepDirection::East, 1).await?;

        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE game_character_equipment_slots SET slot=$1 WHERE item_instance_id=encode($2,'hex')::uuid")
            .bind(slot).bind(id(112).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        step(owner, mover, StepDirection::East, 4).await?;
        if directional {
            step(owner, mover, StepDirection::West, 3).await?;
            step(owner, mover, StepDirection::West, 3).await?;
        }
        Ok(())
    }
}
