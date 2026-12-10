use super::super::fixture::{Harness, debug, id, run};
use super::super::{Dependencies, prepare_current_session, reset};
use super::TestResult;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};
use oteryn_protocol_oteryn as wire;

#[derive(Clone, Copy, Debug)]
pub(super) enum Case {
    BrowseField,
    DailyBoost,
    DepotDetail,
    DepotSearch,
    Hireling,
    HotkeyEquip,
    HotkeyEquipLeatherHelmet,
    HotkeyEquipOpenPvp,
    ItemForge,
    ItemForgeCommitFault(
        crate::durability::character_forge_dust::ForgeCommitPhase,
        bool,
    ),
    ItemForgeTypedRefusal,
    ItemForgeReceiptReadFailed,
    ItemForgeOutOfReach,
    ItemForgeLegacyOutOfReach,
    ItemForgeCapabilityUnavailable,
    M01,
    M02,
    M03,
    M05,
    M06,
    M08,
    M09,
    M10,
    P01,
    P02,
    P03,
    P04,
    P05,
    P09,
    P10,
    P11,
    P12a,
    P12b,
    P12c,
    P13,
    P14,
    P15,
    P16,
    P17,
    P18,
    P21,
    P22a,
    P22b,
    P22c,
    Store,
}

pub(super) fn scenario(case: Case) -> TestResult {
    let started = std::time::Instant::now();
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        eprintln!(
            "CLIENT-E2E-1 {case:?}: elapsed={:?}; SKIPPED (no PostgreSQL admin route); no database evidence",
            started.elapsed()
        );
        return Ok(());
    };
    scenario_with_admin(case, admin)
}

pub(super) fn scenario_with_admin(case: Case, admin: String) -> TestResult {
    let started = std::time::Instant::now();
    let result = std::thread::Builder::new()
        .name(format!("client-e2e-{case:?}"))
        .stack_size(256 << 20)
        .spawn(move || {
            if !matches!(case, Case::HotkeyEquipOpenPvp) {
                return body(case, admin).map_err(|error| error.to_string());
            }
            let mut result = Ok(());
            let lines = oteryn_error_codes::capture(|| {
                result = body(case, admin).map_err(|error| error.to_string());
            });
            result?;
            assert!(
                lines.iter().any(|line| {
                    line.contains("event=hotkey_equip_rejected")
                        && line.contains("stage=payload")
                        && line.contains("command_id=2")
                }),
                "the rejected command emits its operator event"
            );
            eprintln!("POSTGRES_CASE_COMPLETED hotkey_equip_open_pvp");
            Ok(())
        })?
        .join()
        .unwrap_or_else(|_| Err("CLIENT-E2E-1 scenario panicked".to_owned()));
    eprintln!(
        "CLIENT-E2E-1 {case:?}: elapsed={:?}, result={result:?}",
        started.elapsed()
    );
    result.map_err(Into::into)
}

fn body(case: Case, admin: String) -> TestResult {
    run(async move |_| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "client_e2e", true, false).await?;
        prepare_current_session(&h).await?;
        let recovery = if matches!(case, Case::P22c) {
            Some(super::super::house_transfer_fixtures::RecoverySource::start(&h).await?)
        } else {
            None
        };
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let source = match case {
            Case::P17 | Case::P22b => Some(
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                ))
                .as_slice(),
            ),
            _ => None,
        };
        let (controller, activation) =
            super::super::death_ml_loss_composed_fixtures::production_generation_with_source(
                deps.admitted.world_id,
                "content-1",
                source,
            )?;
        deps.room = activation.qualified_room().clone();
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        let index = native.item_index().ok_or("item index")?;
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        // E2E-WORLD-1 puts the interactive object on x=6, next to the actor.
        let fixture_object = match case {
            Case::M03 => "oteryn:item.tibia.i37001",
            Case::M02 | Case::M05 => super::super::autowalk_fixtures::DOOR,
            Case::M06 => "oteryn:item.tibia.i1628",
            Case::M08 => "oteryn:item.tibia.i867",
            Case::M09 => "oteryn:item.tibia.i7236",
            Case::M10 => "oteryn:item.tibia.i3944",
            Case::P14 => "oteryn:item.tibia.i16198",
            Case::P15 => "oteryn:item.tibia.i28558",
            Case::P21 => "oteryn:item.tibia.i25060",
            _ => "oteryn:item.tibia.i2854",
        };
        let alternate_states: &[&str] = match case {
            Case::M08 => &["oteryn:item.tibia.i868"],
            Case::M09 => &["oteryn:item.tibia.i7237"],
            Case::M10 => &["oteryn:item.tibia.i3945"],
            _ => &[],
        };
        let states = alternate_states
            .iter()
            .map(|&key| {
                Ok((
                    key,
                    reference(key).ok_or("fixture successor object")?.get() - 1,
                ))
            })
            .collect::<TestResult<Vec<_>>>()?;
        let (bytes, mut pins) = crate::map::boot::tests::bundle_with_item_states(
            (
                fixture_object,
                reference(fixture_object).ok_or("fixture object")?.get() - 1,
            ),
            (
                "oteryn:item.tibia.i3031",
                reference("oteryn:item.tibia.i3031").ok_or("gold")?.get() - 1,
            ),
            &states,
        );
        let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
        let sector = bundle.sectors.first_mut().ok_or("bundle sector")?;
        if matches!(case, Case::P10 | Case::P14 | Case::P15) {
            sector
                .tiles
                .iter_mut()
                .find(|tile| tile.x == 7)
                .ok_or("resting tile")?
                .flags = 1;
        }
        let object = sector
            .tiles
            .iter_mut()
            .find(|tile| tile.x == 6)
            .ok_or("fixture object tile")?
            .items
            .get_mut(1)
            .ok_or("fixture object item")?;
        match case {
            Case::M03 => {
                object.attrs.teleport = Some((2, 0, (-6_i8).to_ne_bytes()[0]));
                let landing = sector
                    .tiles
                    .iter()
                    .find(|tile| tile.x == 2)
                    .ok_or("plain landing tile")?
                    .clone();
                bundle.manifest.world.floors.push(-6);
                bundle.sectors.push(oteryn_world_bundle::writer::Sector {
                    floor: -6,
                    sx: 0,
                    sy: 0,
                    tiles: vec![landing],
                });
            }
            Case::M02 => {
                // Two doors share one appearance. The x=2 lava cuts off the far one.
                let door = object.clone();
                for tile in &mut sector.tiles {
                    match tile.x {
                        1 | 4 => {
                            tile.items.truncate(1);
                            tile.items[0].palette = 0;
                            tile.items.push(door.clone());
                        }
                        2 => tile.items[0].palette = 1,
                        5 | 6 => tile.items.truncate(1),
                        _ => {}
                    }
                }
            }
            Case::M06 => object.attrs.action = Some(4321),
            Case::P14 | Case::P15 => {
                sector
                    .tiles
                    .iter_mut()
                    .find(|tile| tile.x == 6)
                    .ok_or("training tile")?
                    .flags = 1;
            }
            Case::M05 | Case::M08 | Case::M09 | Case::M10 | Case::P21 => {}
            _ => object.attrs.depot = Some(0),
        }
        use super::super::item_forge_fixtures::support::{FORGE_KEY, place_forge};
        if matches!(
            case,
            Case::P18
                | Case::ItemForge
                | Case::ItemForgeCommitFault(..)
                | Case::ItemForgeTypedRefusal
                | Case::ItemForgeOutOfReach
                | Case::ItemForgeLegacyOutOfReach
        ) {
            let forge_x = if matches!(
                case,
                Case::ItemForgeOutOfReach | Case::ItemForgeLegacyOutOfReach
            ) {
                2
            } else {
                6
            };
            place_forge(&mut bundle, index, (forge_x, 0))?;
        }
        let bytes =
            oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &bundle.spawns)
                .map_err(debug)?;
        pins.digest = oteryn_world_bundle::bundle::read(&bytes)
            .map_err(debug)?
            .digest;
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let world = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: crate::map::overlay::TilePos {
                    x: 7,
                    y: 0,
                    floor: -7,
                },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                if key == FORGE_KEY
                    || key == fixture_object
                        && matches!(case, Case::M02 | Case::M03 | Case::M05 | Case::M06)
                {
                    return crate::map::boot::native_item_definition(Some(native), key);
                }
                if key == fixture_object && matches!(case, Case::P14 | Case::P15 | Case::P21) {
                    return Some(crate::map::facts::ItemDefinition {
                        reference: reference(key)?,
                        solid: Some(matches!(case, Case::P21)),
                        blocks_projectile: matches!(case, Case::P21),
                        pickupable: false,
                        door: false,
                    });
                }
                let policy = native.item_policy(key, "definition-r1")?.record();
                let crate::content::ReferenceItemField::Known(physical) =
                    &policy.semantics.physical
                else {
                    return None;
                };
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key)?,
                    solid: policy.attributes.blocks_movement,
                    blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                    pickupable: physical.pickupable
                        == crate::content::ReferenceItemField::Known(true),
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let frame = if matches!(case, Case::M10) {
            let frame = world.frame_binding_digest(deps.admitted.world_id);
            deps.combat_room = Some(
                deps.room
                    .bundle_view(
                        cells.clone(),
                        frame,
                        world.map_revision_digest(),
                        crate::content::NativeEntryStart {
                            x: 7,
                            y: 0,
                            floor: 7,
                        },
                    )
                    .ok_or("trap combat room")?,
            );
            sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,'policy-1')")
                .bind(id(42).as_slice()).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,'policy-1',2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'m10-client-e2e')")
                .bind(id(42).as_slice()).execute(&h.pool).await?;
            frame
        } else {
            activation.frame_binding().digest()
        };
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            frame,
            world.map_revision_digest(),
            (7, 0, 7),
        );
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
        // Initialize epoch zero from the same issued generation, before seeding value.
        // The cyclopedia seed uses placeholder digests and cannot precede this activation.
        sqlx::query("SELECT game_world_reset_initialize(encode($1,'hex')::uuid,$2,$3,$4,$5,$6,'TIBIA_SERVER_SAVE_BERLIN_06',1)")
            .bind(id(42).as_slice()).bind(world.base().digest().as_slice())
            .bind("client-e2e-bundle")
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(frame.as_slice()).execute(&h.pool).await?;
        if !matches!(case, Case::P01) {
            seed_values(&h).await?;
        }
        if matches!(case, Case::P03 | Case::P09 | Case::P10) {
            super::super::daily_reward_fixtures::epoch(&h, 2).await?;
        }
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4,
            pin,
        )
        .map_err(debug)?;
        if matches!(case, Case::Hireling) {
            deps.actor =
                super::hireling::prepare(h.pool.clone(), &mut runtime, deps.admitted).await?;
        } else {
            let reservation = runtime
                .reserve_fresh_session(deps.admitted.game_session_id)
                .map_err(debug)?;
            deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(
                    deps.actor,
                    MovementLocalPosition {
                        x: 7,
                        y: 0,
                        floor: 7,
                    },
                )
                .map_err(debug)?;
        }
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let premium = if matches!(case, Case::P14 | Case::P21) {
            use crate::gameplay_transport::spell_premium_coordinator::{
                SpellPremiumCoordinator, purchase_fixture,
            };
            let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
            h.root
                .latch_premium_activation(
                    &activation.activation_id,
                    activation.switch_over_us,
                    activation.switch_over_us + 60_000_000,
                )
                .await
                .map_err(debug)?;
            Some(SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation),
                Some(h.root.clone()),
            ))
        } else {
            None
        };
        let mut owner = deps.owner(&h, &authority);
        owner.premium_coordinator = premium.as_ref();
        if matches!(case, Case::P14 | Case::P15) {
            use oteryn_gameplay_progression::loop_training::TrainingRates;
            let rates = TrainingRates::from_json(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../rulesets/training/crystal-201189f-v1.json"
            )))
            .map_err(debug)?;
            std::sync::Arc::get_mut(&mut owner.states)
                .ok_or("training fixture state")?
                .training
                .config = Some(std::sync::Arc::new(rates));
            seed_build(&h, "druid", 1600).await?;
        }
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        if !matches!(case, Case::Hireling) {
            deps.initialize(&owner).await;
        }
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        if matches!(
            case,
            Case::DailyBoost
                | Case::P09
                | Case::P10
                | Case::P14
                | Case::P15
                | Case::P21
                | Case::M10
                | Case::HotkeyEquip
                | Case::HotkeyEquipLeatherHelmet
                | Case::HotkeyEquipOpenPvp
        ) {
            // Boost replies and equipment checkpoints fence the actor against the durable lease.
            deps.runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    deps.admitted.game_session_id,
                    current.current_character_lease(),
                )
                .map_err(debug)?;
        }
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        deps.bind_lease(admitted.item_fence.ok_or("item fence")?)
            .await?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&h.pool).await?;
        if matches!(case, Case::Store) {
            owner.store = Some(super::super::store_fixtures::platform(
                admitted.world_id.as_bytes(),
            ));
        }
        if matches!(case, Case::P14 | Case::P15) {
            owner.admit_loop_training(&mut admitted).await;
        }
        let mut offers = owner.offered_capabilities().to_vec();
        offers =
            crate::gameplay_transport::daily_boost::offered(&offers, owner.daily_boost_available());
        if matches!(case, Case::P09) {
            offers = crate::gameplay_transport::daily_reward::offered(
                &offers,
                owner.daily_reward_available(),
            );
        }
        if matches!(case, Case::P03) {
            offers = crate::gameplay_transport::prey::offered(&offers, owner.prey_available());
        }
        let capability = match case {
            Case::BrowseField => 230,
            Case::DailyBoost => 151,
            Case::DepotDetail | Case::DepotSearch => 153,
            Case::Hireling => 165,
            Case::HotkeyEquip | Case::HotkeyEquipLeatherHelmet => {
                wire::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_V1
            }
            Case::HotkeyEquipOpenPvp => wire::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1,
            Case::P18
            | Case::ItemForge
            | Case::ItemForgeCommitFault(..)
            | Case::ItemForgeTypedRefusal
            | Case::ItemForgeReceiptReadFailed
            | Case::ItemForgeOutOfReach
            | Case::ItemForgeLegacyOutOfReach
            | Case::ItemForgeCapabilityUnavailable => wire::item_forge::CAPABILITY_ITEM_FORGE_V1,
            Case::M01 => wire::target_move::CAPABILITY_TARGET_MOVE_V1,
            Case::M03 => wire::world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
            Case::M02 | Case::M05 | Case::M06 | Case::M08 | Case::M09 | Case::M10 => {
                wire::world_map::CAPABILITY_WORLD_MAP_VIEW_V1
            }
            Case::P01 => wire::charm_progression::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1,
            Case::P02 => wire::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
            Case::P03 => wire::prey::CAPABILITY_PREY_V1,
            Case::P04 | Case::P05 => wire::task_board::CAPABILITY_TASK_BOARD_V1,
            Case::P09 => wire::daily_reward::CAPABILITY_DAILY_REWARD_ACCESS_V1,
            Case::P10 => wire::rest_status::CAPABILITY_REST_STATUS_V1,
            Case::P14 | Case::P15 => wire::loop_training::CAPABILITY_TRAINING_V1,
            Case::P21 => wire::imbuement::CAPABILITY_IMBUE_V1,
            Case::P13 => wire::loyalty_skills::CAPABILITY_LOYALTY_SKILLS_V1,
            Case::P16 => wire::death_protection::CAPABILITY_DEATH_AND_BLESSINGS_V1,
            Case::P12a => wire::character_info::CAPABILITY_CHARACTER_INFO_V1,
            Case::P11 | Case::P12b | Case::P12c => {
                wire::cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1
            }
            Case::P17 => wire::exiva::CAPABILITY_EXIVA_SETTINGS_V1,
            Case::P22a | Case::P22b | Case::P22c => {
                wire::cyclopedia_tracker::CAPABILITY_CYCLOPEDIA_TRACKER_V1
            }
            Case::Store => 154,
        };
        // Use the registry's real prerequisite closure; never manufacture an offer.
        let mut supported = if matches!(case, Case::P22c) {
            super::p22c::CAPS.to_vec()
        } else {
            vec![capability]
        };
        if matches!(
            case,
            Case::M01 | Case::M02 | Case::M03 | Case::M05 | Case::M06 | Case::M10
        ) {
            supported.push(wire::logout::CAPABILITY_LOGOUT_V1);
        }
        if matches!(
            case,
            Case::M02 | Case::M05 | Case::M06 | Case::M08 | Case::M09 | Case::M10
        ) {
            supported.extend([11, 13, 15]);
        }
        if matches!(case, Case::P14 | Case::P15 | Case::P21) {
            supported.extend([4, 6, 18]);
        }
        if matches!(case, Case::P21) {
            supported.extend([11, 15, 470]);
        }
        if matches!(case, Case::P09) {
            supported.push(1); // Query also attempts the shrine USE.
        }
        if matches!(
            case,
            Case::P18
                | Case::ItemForgeCommitFault(..)
                | Case::ItemForgeTypedRefusal
                | Case::ItemForgeReceiptReadFailed
                | Case::ItemForgeOutOfReach
                | Case::ItemForgeCapabilityUnavailable
        ) {
            supported.push(wire::refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1);
        }
        let mut at = 0;
        while at < supported.len() {
            if let Some(offer) = offers.iter().find(|offer| offer.id == supported[at]) {
                for required in offer.requires {
                    if !supported.contains(required) {
                        supported.push(*required);
                    }
                }
            }
            at += 1;
        }
        supported.sort_unstable();
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offers, &supported).ok_or("selection")?;
        // Store deliberately stops here until production composition offers it.
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(capability),
            "{case:?} is not offered by composed server"
        );
        match case {
            Case::BrowseField => super::browse_field::exercise(&h, &owner, &mut admitted).await?,
            Case::DailyBoost => super::daily_boost::exercise(&h, &owner, &mut admitted).await?,
            Case::DepotDetail => super::depot_search::detail(&h, &owner, &mut admitted).await?,
            Case::DepotSearch => super::depot_search::exercise(&h, &owner, &mut admitted).await?,
            Case::Hireling => super::hireling::exercise(&h, &owner, &mut admitted).await?,
            Case::HotkeyEquip => super::hotkey_equip::exercise(&h, &owner, &mut admitted).await?,
            Case::HotkeyEquipLeatherHelmet => {
                super::hotkey_equip::exercise_leather_helmet(&h, &owner, admitted).await?;
            }
            Case::HotkeyEquipOpenPvp => {
                super::hotkey_equip::exercise_open_pvp(&h, &owner, admitted).await?;
            }
            Case::ItemForge | Case::ItemForgeCommitFault(..) => {
                super::item_forge::exercise(
                    &h,
                    &owner,
                    &mut admitted,
                    match case {
                        Case::ItemForgeCommitFault(phase, fail_read) => Some((phase, fail_read)),
                        _ => None,
                    },
                )
                .await?;
            }
            Case::ItemForgeTypedRefusal
            | Case::ItemForgeReceiptReadFailed
            | Case::ItemForgeOutOfReach => {
                super::item_forge::exercise_refusal(&h, &owner, &mut admitted, case).await?;
            }
            Case::ItemForgeLegacyOutOfReach => {
                super::item_forge::exercise_legacy_reach(&h, &owner, &mut admitted).await?;
            }
            Case::ItemForgeCapabilityUnavailable => {
                owner.active_generation = None;
                super::item_forge::exercise_capability_unavailable(&h, &owner, admitted).await?;
            }
            Case::M01 => super::m01::exercise(&h, &owner, admitted).await?,
            Case::M02 => super::m02::exercise(&h, &owner, admitted).await?,
            Case::M03 => super::m03::exercise(&h, &owner, admitted).await?,
            Case::M05 => super::m05::exercise(&h, &owner, admitted).await?,
            Case::M06 => super::m06::exercise(&h, &owner, admitted).await?,
            Case::M08 => super::m08::exercise(&h, &owner, admitted).await?,
            Case::M09 => super::m09::exercise(&h, &owner, admitted).await?,
            Case::M10 => super::m10::exercise(&h, &owner, admitted).await?,
            Case::P01 => super::p01::exercise(&h, &owner, admitted).await?,
            Case::P02 => super::p02::exercise(&h, &owner, admitted).await?,
            Case::P03 => super::p03::exercise(&h, &owner, admitted).await?,
            Case::P04 => super::p04::exercise(&h, &owner, admitted).await?,
            Case::P05 => super::p05::exercise(&h, &owner, admitted).await?,
            Case::P09 => super::p09::exercise(&h, &owner, admitted).await?,
            Case::P10 => super::p10::exercise(&h, &owner, admitted).await?,
            Case::P11 => super::p11::exercise(&h, &owner, admitted).await?,
            Case::P12a => super::p12a::exercise(&h, &owner, admitted).await?,
            Case::P12b => super::p12b::exercise(&h, &owner, admitted).await?,
            Case::P12c => super::p12c::exercise(&h, &owner, admitted).await?,
            Case::P13 => super::p13::exercise(&h, &owner, admitted).await?,
            Case::P14 => super::p14::exercise(&h, &owner, admitted).await?,
            Case::P15 => super::p15::exercise(&h, &owner, admitted).await?,
            Case::P16 => super::p16::exercise(&h, &owner, admitted).await?,
            Case::P17 => super::p17::exercise(&h, &owner, admitted).await?,
            Case::P18 => super::p18::exercise(&h, &owner, admitted).await?,
            Case::P21 => super::p21::exercise(&h, &owner, admitted).await?,
            Case::P22a => super::p22a::exercise(&h, &owner, admitted).await?,
            Case::P22b => super::p22b::exercise(&h, &owner, admitted).await?,
            Case::P22c => super::p22c::exercise(&h, &owner, admitted).await?,
            Case::Store => super::store::exercise(&h, &owner, &mut admitted).await?,
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

// Value preconditions from the cyclopedia fixture, without its unrelated reset epoch.
async fn seed_values(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now())")
        .execute(&mut *tx)
        .await?;
    let uuid = |n| crate::durability::item_fee_burn::test_support::uuid(n);
    let seed = format!(
        "INSERT INTO game_account_bank_operations(operation_occurrence_id,transaction_id,event_id,kind,request_binding,acting_character_id,account_id,world_id,channel_id,runtime_scope_ownership_generation,amount,outcome,occurred_at,envelope_sha256,committed_at,planned_platinum_item_instance_id,planned_gold_item_instance_id,backpack_item_instance_id) VALUES({}, {}, {},1,sha256('seed'),{},{},{},{},1,1000,0,1,sha256('seed'),0,{},{},{}); INSERT INTO game_account_bank_entries(entry_id,transaction_id,account_id,world_id,kind,amount,balance_before,balance_after,acting_character_id) VALUES({},{},{},{},1,1000,0,1000,{}); INSERT INTO game_account_bank_balances VALUES({},{},1000,{});",
        uuid(80),
        uuid(81),
        uuid(82),
        uuid(41),
        uuid(40),
        uuid(42),
        uuid(43),
        uuid(83),
        uuid(84),
        uuid(70),
        uuid(85),
        uuid(81),
        uuid(40),
        uuid(42),
        uuid(41),
        uuid(40),
        uuid(42),
        uuid(85)
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(seed))
        .execute(&mut *tx)
        .await?;
    let seed = format!(
        "{}{} INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES({},{},{},{}); INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES({},{},{},{},1,{});",
        crate::durability::item_fee_burn::test_support::item(
            70,
            "oteryn:item.tibia.i2854",
            "definition-r1",
            1
        ),
        crate::durability::item_fee_burn::test_support::item(
            72,
            "oteryn:item.tibia.i3031",
            "definition-r1",
            5
        ),
        uuid(41),
        uuid(70),
        uuid(42),
        uuid(74),
        uuid(41),
        uuid(70),
        uuid(72),
        uuid(42),
        uuid(75)
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(seed))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Same envelope codec used by the session's gated_command path. The existing fixture
/// drives serve_admitted over a duplex gameplay connection and decodes COMMAND_RESULT.
pub(super) async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let (status, bytes) = super::super::cyclopedia_fixtures::support::exchange(
        owner, admitted, command, kind, payload,
    )
    .await?;
    assert!(
        matches!(
            status,
            wire::CommandStatus::Accepted | wire::CommandStatus::DuplicateReplay
        ),
        "{kind}/{command}: {status:?}"
    );
    Ok(bytes)
}

pub(super) async fn count(h: &Harness, sql: &'static str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(sql).fetch_one(&h.pool).await?)
}

/// Retain actual server events as well as replies (rather than inventing a client delta).
pub(super) async fn events(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    commands: &[(u64, u32, Vec<u8>)],
) -> TestResult<Vec<Vec<u8>>> {
    let mut input = Vec::new();
    for (id, kind, payload) in commands {
        let frame = wire::encode_client_command(
            admitted.continuity.connection_generation,
            &wire::ClientCommandValue {
                command_id: *id,
                command_type: *kind,
                payload,
            },
        )
        .map_err(debug)?;
        input.extend(u32::try_from(frame.len())?.to_be_bytes());
        input.extend(frame);
    }
    let (end, output) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        super::super::weather_wire_fixtures::fixture_access::serve_input(owner, admitted, &input),
    )
    .await??;
    assert!(end.contains("AdmittedThenDisconnected"), "{end}");
    let mut at = 0;
    let mut frames = Vec::new();
    while at < output.len() {
        let size =
            u32::from_be_bytes(output.get(at..at + 4).ok_or("frame length")?.try_into()?) as usize;
        at += 4;
        frames.push(output.get(at..at + size).ok_or("truncated frame")?.to_vec());
        at += size;
    }
    Ok(frames)
}

pub(super) use super::super::source_boss_handoff_fixtures::with_step_peer as with_client;
pub(super) use oteryn_dev_client::client_runtime as client;
pub(super) type ClientSession = oteryn_session::Session<tokio::io::DuplexStream>;

pub(super) async fn tracker_add(
    session: &mut ClientSession,
    panel: &mut oteryn_client_ui::cyclopedia_tracker::CyclopediaTrackerPanel,
    key: &str,
    expected: client::CommandStatus,
) -> TestResult {
    use oteryn_client_ui::cyclopedia_tracker as ui;

    panel.creature_key = key.into();
    let command = ui::request(panel, ui::Intent::Add).ok_or("tracker add command")?;
    let result = client::raw_feature::send(session, &command).await?;
    assert_eq!(result.status, expected);
    assert_eq!(
        ui::apply_result(panel, &result),
        expected == client::CommandStatus::Accepted
    );
    assert!(!panel.pending);
    Ok(())
}

pub(super) async fn tracked_keys(h: &Harness, kind: i16) -> TestResult<Vec<String>> {
    Ok(sqlx::query_scalar("SELECT creature_key FROM game_character_cyclopedia_tracker WHERE character_id=encode($1,'hex')::uuid AND tracker_kind=$2 ORDER BY creature_key")
        .bind(id(41).as_slice()).bind(kind).fetch_all(&h.pool).await?)
}

pub(super) async fn logout_position(
    h: &Harness,
    session: &mut ClientSession,
    expected: (i32, i32, i16),
) -> TestResult {
    assert_eq!(
        session.logout().await?.result,
        Some(oteryn_session::LogoutResult::Accepted)
    );
    let saved: (i32, i32, i16) = sqlx::query_as(
        "SELECT tile_x,tile_y,tile_floor FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid",
    ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(saved, expected);
    Ok(())
}

pub(super) async fn seed_build(h: &Harness, vocation: &str, mana: i64) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_character_build_state(character_id,vocation,magic_level,mana_spent,
         fist_level,fist_tries,club_level,club_tries,sword_level,sword_tries,axe_level,axe_tries,
         distance_level,distance_tries,shielding_level,shielding_tries,fishing_level,fishing_tries,
         committed_character_revision,last_build_occurrence_id)
         VALUES(encode($1,'hex')::uuid,$2,1,$3,11,45,11,45,11,45,11,45,11,27,11,95,11,19,
         2,encode($4,'hex')::uuid)
         ON CONFLICT(character_id) DO UPDATE SET vocation=EXCLUDED.vocation,magic_level=1,
         mana_spent=EXCLUDED.mana_spent,fist_level=11,fist_tries=45,club_level=11,club_tries=45,
         sword_level=11,sword_tries=45,axe_level=11,axe_tries=45,distance_level=11,distance_tries=27,
         shielding_level=11,shielding_tries=95,fishing_level=11,fishing_tries=19",
    )
    .bind(id(41).as_slice()).bind(vocation).bind(mana).bind(id(30).as_slice())
    .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

pub(super) async fn set_points(h: &Harness, points: i64) -> TestResult {
    sqlx::query(
        "INSERT INTO game_account_loyalty_projections(account_id,loyalty_points,platform_revision)
         SELECT account_id,$2,1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid
         ON CONFLICT(account_id) DO UPDATE SET loyalty_points=EXCLUDED.loyalty_points,
         platform_revision=game_account_loyalty_projections.platform_revision+1",
    )
    .bind(id(41).as_slice())
    .bind(points)
    .execute(&h.pool)
    .await?;
    Ok(())
}

pub(super) async fn task_board(
    session: &mut ClientSession,
    panel: &mut oteryn_client_ui::task_board::TaskBoardPanel,
    intent: oteryn_client_ui::task_board::FullIntent,
) -> TestResult<bool> {
    use oteryn_client_ui::task_board as ui;

    let command = ui::full_request(panel, intent).ok_or("Task Board command")?;
    let result = client::raw_feature::send(session, &command).await?;
    assert_eq!(result.status, client::CommandStatus::Accepted);
    Ok(ui::apply_full_result(panel, &result))
}

pub(super) fn object_pose(
    session: &ClientSession,
    position: oteryn_session::ActorPosition,
) -> TestResult<(oteryn_session::world_map::MapViewHeader, u16, u64)> {
    let map = session.world_map_snapshot().ok_or("native map view")?;
    let tile = map
        .tiles
        .iter()
        .find(|tile| tile.position == position)
        .ok_or("object tile")?;
    let object = tile.items.get(1).ok_or("object item")?;
    let oteryn_session::world_map::MapOrigin::BaseOrdinal {
        ordinal: 1,
        object_revision,
    } = object.origin
    else {
        return Err("object lost its stable map ordinal".into());
    };
    Ok((map.header, object.appearance_id, object_revision))
}

pub(super) fn object_use(
    session: &ClientSession,
    position: oteryn_session::ActorPosition,
) -> TestResult<client::world_interaction::Command> {
    use super::super::autowalk_fixtures;
    use client::world_interaction as interaction;
    let (header, _, revision) = object_pose(session, position)?;
    let target = autowalk_fixtures::object(
        header.bundle_digest,
        autowalk_fixtures::pos(u16::try_from(position.x)?, u16::try_from(position.y)?),
        revision,
    )?;
    Ok(interaction::Command {
        target: interaction::Target::Object(target),
        action: interaction::Action::Use,
        selection: Some(interaction::Selection {
            position,
            binding: Some((
                header.content_generation,
                header.bundle_digest,
                header.reset_epoch,
            )),
        }),
    })
}

pub(super) fn vertical_scenario(
    case: u8,
    parameter: Option<&'static str>,
    refusal: &'static str,
    destination: (i32, i32, i16),
    mana_cost: u32,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run(
        "native-client-vertical",
        move || {
            run(async move |admin| {
                super::super::vertical_move_fixtures::client_scenario(
                admin, case, async |h, owner, mut admitted, spell| {
                    Some(async {
                        admitted.first_entry = FirstEntryOutcome::Positioned;
                        admitted.item_fence = Some(
                            super::super::death_ml_loss_composed_fixtures::current_fence(owner, admitted.game_session_id)
                                .await?.item_fence(),
                        );
                        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                            owner.offered_capabilities(), &[3, 4, 6, 21, 608],
                        ).ok_or("vertical spell client capabilities")?;
                        assert!(admitted.continuity.selected_capabilities.contains(608));
                        with_client(owner, admitted, async |mut session| {
                            let start = session.world_spatial().actor_position;
                            let mana = session.actor_vitals().ok_or("caster vitals")?.mana;
                            let invalid = client::spell::parameter_cast(spell, Some("sideways".into())).ok_or("invalid-direction cast")?;
                            let result = client::raw_feature::send(&mut session, &invalid).await?;
                            assert_eq!(result.status, client::CommandStatus::Rejected);
                            let (message, _) = spell_feedback(&mut session)?;
                            assert_eq!(message, refusal);
                            assert_eq!(session.world_spatial().actor_position, start);
                            assert_eq!(session.actor_vitals().ok_or("retained caster vitals")?.mana, mana);

                            let command = client::spell::parameter_cast(spell, parameter.map(str::to_owned)).ok_or("vertical cast")?;
                            let result = client::raw_feature::send(&mut session, &command).await?;
                            assert_eq!(result.status, client::CommandStatus::Accepted);
                            let (_, cue) = spell_feedback(&mut session)?;
                            assert!(matches!(cue, Some(client::item_effects::PresentationEventKind::MagicEffect { effect_id: 11, .. })));
                            session.service_liveness(std::time::Duration::from_millis(50)).await?;
                            let at = session.world_spatial().actor_position;
                            assert_eq!((at.x, at.y, at.floor), destination);
                            let remaining = mana.checked_sub(mana_cost).ok_or("fixture mana")?;
                            assert_eq!(session.actor_vitals().ok_or("updated caster vitals")?.mana, remaining);
                            logout_position(h, &mut session, destination).await?;
                            assert_eq!(count(h, "SELECT mana::bigint FROM game_character_last_positions").await?, i64::from(remaining));
                            Ok(())
                        }).await
                    }.await)
                },
            ).await
            })
        },
    )
}

pub(super) fn spell_feedback(
    session: &mut ClientSession,
) -> TestResult<(String, Option<client::item_effects::PresentationEventKind>)> {
    session
        .take_events()
        .into_iter()
        .find_map(|event| match event {
            oteryn_session::SessionEvent::ParameterSpellCast { result, position } => Some(
                oteryn_client_ui::spell_action_bar::parameter_cast_feedback(&result, position),
            ),
            _ => None,
        })
        .ok_or_else(|| "parameter spell was not projected to the client".into())
}

pub(super) fn use_tool(
    session: &ClientSession,
    position: oteryn_session::ActorPosition,
    appearance: u16,
) -> TestResult<client::world_interaction::Command> {
    let mut command = object_use(session, position)?;
    command.action = client::world_interaction::Action::UseOn(carried_handle(session, appearance)?);
    Ok(command)
}

pub(super) fn carried_handle(
    session: &ClientSession,
    appearance: u16,
) -> TestResult<oteryn_session::ItemHandle> {
    session
        .inventory()
        .ok_or("tool inventory")?
        .entries
        .iter()
        .find(|entry| entry.appearance_id == appearance)
        .map(|entry| entry.handle)
        .ok_or_else(|| "carried tool not found".into())
}

pub(super) fn map_handle(
    session: &ClientSession,
    appearance: u16,
) -> TestResult<oteryn_session::ItemHandle> {
    use oteryn_session::world_map::MapOrigin;
    session
        .world_map_snapshot()
        .ok_or("training map")?
        .tiles
        .iter()
        .flat_map(|tile| &tile.items)
        .find_map(|item| match item.origin {
            MapOrigin::Handle(handle) if item.appearance_id == appearance => Some(handle),
            _ => None,
        })
        .ok_or_else(|| "training object has no map handle".into())
}

pub(super) fn varint_field(out: &mut Vec<u8>, tag: u8, mut value: u64) {
    out.push(tag);
    while value >= 128 {
        out.push((value as u8 & 127) | 128);
        value >>= 7;
    }
    out.push(value as u8);
}

pub(super) fn wheel_scenario(
    drive: impl for<'h> AsyncFnOnce(
        &'h Harness,
        ClientSession,
        oteryn_client_ui::wheel_allocation::WheelPanel,
    ) -> TestResult
    + Send
    + 'static,
) -> TestResult {
    use super::super::atelier_fixtures::fixture as atelier;
    use super::super::tutorial_vitals_fixture as vitals;
    use crate::durability::character_wheel::WheelRuleset;
    use crate::durability::fresh_admission::FreshAdmissionStore;
    use crate::durability::npc_purchase::PurchaseOutcome;
    use crate::gameplay_transport::{
        item_fence_of,
        spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
    };
    use oteryn_client_ui::wheel_allocation::{Intent, WheelPanel};
    use oteryn_gameplay_progression::wheel_gem_data::WheelGemData;
    use std::sync::Arc;

    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("client-e2e-wheel".into())
        .stack_size(256 << 20)
        .spawn(move || {
            run(async move |admin| {
                let h = Harness::create_with_admission_seed(admin, "client_e2e_wheel", true, false).await?;
                let request = prepare_current_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
                let (generation, pin) =
                    super::super::death_ml_loss_composed_fixtures::production_generation_with_source(
                        world,
                        "content-1",
                        Some(include_bytes!(concat!(
                            env!("CARGO_MANIFEST_DIR"),
                            "/../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
                        ))),
                    )?;
                vitals::publish_native_activation(&h, &pin).await?;
                let room = pin.qualified_room().clone();
                let deps = Dependencies::with_content(
                    pin.into_channel_parts().0,
                    room,
                    crate::spell::cast::v1_spell_book().map_err(debug)?,
                )?;
                let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
                h.root.latch_premium_activation(
                    &activation.activation_id,
                    activation.switch_over_us,
                    activation.switch_over_us + 60_000_000,
                ).await.map_err(debug)?;
                let gate = SpellPremiumCoordinator::new(
                    consumer, Some(clock), Some(activation), Some(h.root.clone()),
                );
                let data = WheelGemData::embedded().map_err(debug)?;
                let mut owner = deps.owner(&h, &authority);
                owner.active_generation = generation.active();
                owner.wheel_ruleset = Some(Arc::new(
                    WheelRuleset::from_catalogue(data.revision(), data.wheel()).map_err(debug)?,
                ));
                owner.premium_coordinator = Some(&gate);
                owner.rooms = crate::gameplay_transport::composed_test_owner::test_rooms(
                    Some(&deps.room), Some(&deps.room),
                );
                let session = deps.admitted.game_session_id;
                owner.admit_premium(id(40), session);
                atelier::eligible_at_level(&h.pool, 51).await?;
                let purchase = atelier::prepare(&h).await?;
                let fence = owner.current_quest_fence(session).await.map_err(debug)?.ok_or("promotion fence")?;
                let purchase = owner.revision_sequencer.acquire(fence.character_id).await
                    .commit_npc_purchase(&h.root, &authority, &h.node, fence, purchase, &gate)
                    .await.map_err(debug)?;
                assert!(matches!(purchase, PurchaseOutcome::Committed(_)));
                vitals::native_asset_revisions(&h, generation.active().ok_or("native Wheel generation")?).await?;
                vitals::admit(&owner, &deps, &request).await?;
                assert!(owner.refresh_and_apply_spell_access(deps.actor, session).await.premium_gate().premium_current());
                owner.admit_wheel_session(session).await;
                let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
                    .current_session_at(session).await?;
                deps.runtime.lock().await
                    .bind_attacker_lease(deps.actor, session, current.current_character_lease())
                    .map_err(debug)?;
                let mut admitted = deps.admitted;
                admitted.first_entry = FirstEntryOutcome::Positioned;
                admitted.item_fence = item_fence_of(current);
                admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                    owner.offered_capabilities(), &[wire::wheel::CAPABILITY_WHEEL_ALLOCATION_V1],
                ).ok_or("Wheel capability selection")?;
                assert!(admitted.continuity.selected_capabilities.contains(wire::wheel::CAPABILITY_WHEEL_ALLOCATION_V1));
                with_client(&owner, admitted, async |mut peer| {
                    let mut panel = WheelPanel { selected: true, ..Default::default() };
                    assert_eq!(wheel_action(&mut peer, &mut panel, Intent::Refresh, 159).await?, client::CommandStatus::Accepted);
                    drive(&h, peer, panel).await
                }).await?;
                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await
            }).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "client Wheel scenario panicked")?
        .map_err(Into::into)
}

pub(super) async fn wheel_action(
    session: &mut ClientSession,
    panel: &mut oteryn_client_ui::wheel_allocation::WheelPanel,
    intent: oteryn_client_ui::wheel_allocation::Intent,
    occurrence: u8,
) -> TestResult<client::CommandStatus> {
    use oteryn_client_ui::wheel_allocation as ui;
    let command = ui::request(panel, intent, id(occurrence)).ok_or("Wheel panel command")?;
    let response = client::wheel_allocation::send(session, &command).await?;
    assert!(ui::apply_result(panel, &response), "wheel and atelier view");
    assert!(panel.synchronized);
    Ok(response.status)
}
