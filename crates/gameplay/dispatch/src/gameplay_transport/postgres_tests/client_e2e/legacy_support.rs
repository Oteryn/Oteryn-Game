pub(super) use super::super::client_e2e_runtime::{join_selected, play_selected};
use super::super::fixture::{Harness, debug, id, run};
pub(super) use super::super::source_boss_handoff_fixtures::with_step_peer;
pub(super) use super::super::weather_wire_fixtures::fixture_access::with_client;
use super::super::{Dependencies, prepare_current_session, reset};
use super::TestResult;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};
pub(super) use oteryn_dev_client::client_runtime as runtime;
use oteryn_protocol_oteryn as wire;

#[derive(Clone, Copy, Debug)]
pub(super) enum Case {
    Add0012,
    Add0066,
    Add0083,
    Add0146,
    BrowseField,
    DailyBoost,
    DailyBoostAfterRelog,
    DepotDetail,
    DepotSearch,
    DepotSearchRollback,
    E01,
    E02,
    E03,
    E05,
    E06,
    E07,
    E08,
    E09,
    E10,
    E11,
    HotkeyEquip,
    HotkeyEquipLeatherHelmet,
    HotkeyEquipOpenPvp,
    I01,
    I04,
    I05,
    I07,
    I08,
    I09,
    I10,
    I11,
    I12,
    I13,
    I14,
    I15,
    I17a,
    I17b,
    I17c,
    I17d,
    I19,
    ItemForge,
    ItemForgeCapabilityUnavailable,
    ItemForgeCommitFault(
        crate::durability::character_forge_dust::ForgeCommitPhase,
        bool,
    ),
    ItemForgeLegacyOutOfReach,
    ItemForgeOutOfReach,
    ItemForgeReceiptReadFailed,
    ItemForgeTypedRefusal,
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
    S01,
    S02,
    S03,
    S04a,
    S04b,
    S04c,
    S05,
    S06,
    S08,
    S09,
    S11,
    S12,
    S14a,
    S18,
    S19,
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
        let h = if matches!(case, Case::S06) {
            Harness::create_appearance(admin, "client_e2e_appearance").await?
        } else {
            Harness::create_with_admission_seed(admin, "client_e2e", true, false).await?
        };
        let recovery = if matches!(case, Case::DailyBoostAfterRelog) {
            let recovery = super::super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            Some(recovery)
        } else {
            prepare_current_session(&h).await?;
            // Both cases resume a lost session, which needs current source evidence.
            if matches!(case, Case::P22c | Case::DepotSearchRollback) {
                Some(super::super::house_transfer_fixtures::RecoverySource::start(&h).await?)
            } else {
                None
            }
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
        let (controller, activation) = if matches!(case, Case::S06) {
            use crate::content::native_gameplay::test_support::cosmetics_fixture::{
                activated_with_optional_cosmetics, cosmetics_test_packet,
            };
            let mut packet = cosmetics_test_packet();
            packet["authoring"]["document"]["content_revision"] = "content-1".into();
            activated_with_optional_cosmetics(
                deps.admitted.world_id,
                None,
                Some(&serde_json::to_vec(&packet)?),
            )
        } else {
            super::super::death_ml_loss_composed_fixtures::production_generation_with_source(
                deps.admitted.world_id,
                "content-1",
                source,
            )?
        };
        deps.room = activation.qualified_room().clone();
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        let index = native.item_index().ok_or("item index")?;
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let floor_item = if matches!(case, Case::E09) {
            super::e09::MAILBOX
        } else {
            "oteryn:item.tibia.i3031"
        };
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
                floor_item,
                reference(floor_item).ok_or("fixture tile item")?.get() - 1,
            ),
            &states,
        );
        let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
        let mut extra_sector = None;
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
                extra_sector = Some(oteryn_world_bundle::writer::Sector {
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
        if matches!(case, Case::P14 | Case::P15) {
            // Bundle spell facts require a source appearance and fixed base items.
            bundle.manifest.palette[0].key = "oteryn:terrain.tibia.i100".into();
            let actor_tile = sector
                .tiles
                .iter_mut()
                .find(|tile| tile.x == 7 && tile.y == 0)
                .ok_or("training actor tile")?;
            actor_tile.items.truncate(1); // The shared bundle puts a loose coin here.
        }
        bundle.sectors.extend(extra_sector);
        if matches!(case, Case::S09) {
            let start = bundle
                .sectors
                .first_mut()
                .ok_or("bundle sector")?
                .tiles
                .iter_mut()
                .find(|tile| tile.x == 7 && tile.y == 0)
                .ok_or("start tile")?;
            start.flags |= 8; // OTBM NOLOGOUT.
        }
        if matches!(case, Case::E09) {
            let sector = bundle.sectors.first_mut().ok_or("bundle sector")?;
            let start = sector
                .tiles
                .iter_mut()
                .find(|tile| tile.x == 7)
                .ok_or("start tile")?;
            let mut mailbox = start.clone();
            start.items.truncate(1);
            mailbox.x = 8;
            sector.tiles.push(mailbox);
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
                    || matches!(case, Case::E09) && key == super::e09::MAILBOX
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
                if matches!(case, Case::M10)
                    && (key == fixture_object || alternate_states.contains(&key))
                {
                    // Both spike states are walkable fixtures with pinned Item references.
                    // Their native profiles leave the physical field unknown.
                    return Some(crate::map::facts::ItemDefinition {
                        reference: reference(key)?,
                        solid: Some(false),
                        blocks_projectile: false,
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
        if matches!(case, Case::P14 | Case::P15) {
            for x in [6, 7] {
                let tile = cells
                    .spell_tiles()
                    .lookup(cells.scope(), crate::content::LogicalCell { x, y: 0, z: 7 })
                    .map_err(debug)?;
                assert!(tile.flags().protection_zone, "training tile ({x}, 0, 7)");
            }
        }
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
        if matches!(case, Case::E01) {
            super::e01::seed_coins(&h).await?;
        } else if !matches!(case, Case::P01) {
            seed_values(&h).await?;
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
        deps.runtime = tokio::sync::Mutex::new(runtime);
        use crate::gameplay_transport::spell_premium_coordinator::{
            SpellPremiumCoordinator, purchase_fixture,
        };
        let market_premium = matches!(case, Case::E05 | Case::E06);
        let premium = if market_premium || matches!(case, Case::P14 | Case::P21 | Case::S14a) {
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
        } else if matches!(case, Case::S04b) {
            let (consumer, clock, _, _) = purchase_fixture::current(id(40));
            Some(SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                None,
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
        }
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        if matches!(case, Case::M01) {
            owner.test_step_wait_receipts = Some(true);
        }
        deps.initialize(&owner).await;
        if market_premium {
            owner.admit_premium(id(40), deps.admitted.game_session_id);
            owner
                .admit_promotion(deps.admitted.game_session_id, deps.admitted.item_fence)
                .await
                .map_err(debug)?;
            assert!(
                owner
                    .session_premium_gate(deps.admitted.game_session_id)
                    .await
                    .premium_current()
            );
        }
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        if matches!(
            case,
            Case::Add0012
                | Case::Add0066
                | Case::DailyBoost
                | Case::DailyBoostAfterRelog
                | Case::P09
                | Case::P10
                | Case::P14
                | Case::P15
                | Case::P21
                | Case::M10
                | Case::HotkeyEquip
                | Case::HotkeyEquipLeatherHelmet
                | Case::HotkeyEquipOpenPvp
                | Case::S02
                | Case::S05
                | Case::S06
                | Case::S08
                | Case::S09
                | Case::S14a
                | Case::E05
                | Case::E06
                | Case::I17c
                | Case::I14
                | Case::I15
                | Case::I17a
                | Case::I17b
                | Case::I17d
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
        if matches!(
            case,
            Case::M01 | Case::M02 | Case::M03 | Case::M05 | Case::M06 | Case::M10
        ) {
            // These cases pre-position a fresh actor, bypassing the first-entry tracker.
            let fence = crate::gameplay_transport::AdmissionRetryBudget::for_root(
                &admitted.game_session_id,
                owner.root,
            )
            .retry_command_guard(async || {
                owner
                    .current_quest_fence_durable(admitted.game_session_id)
                    .await
            })
            .await?
            .ok_or("movement gameplay fence")?;
            assert!(owner.track_restored(
                admitted.game_session_id,
                deps.actor,
                &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
                fence,
            ));
        }
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&h.pool).await?;
        // E11 gifts coins under STORE_V1, which is offered only with a Store peer.
        if matches!(case, Case::E10 | Case::E11 | Case::Store) {
            owner.store = Some(super::super::store_fixtures::platform(
                admitted.world_id.as_bytes(),
            ));
        }
        if matches!(case, Case::P14 | Case::P15) {
            if matches!(case, Case::P15) {
                super::p15::prepare_build(&owner, admitted.game_session_id).await?;
            }
            owner.admit_loop_training(&mut admitted).await;
        }
        if matches!(case, Case::E11) {
            owner.coins = Some(super::e11::platform(&h).await?);
        }
        if matches!(case, Case::P04 | Case::P05) {
            let lowered =
                oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?;
            owner.quest_catalogue = Some(std::sync::Arc::new(
                oteryn_gameplay_quests::quest::task_board::extend(lowered.catalogue())
                    .map_err(debug)?,
            ));
            owner
                .refresh_quest_session(admitted.game_session_id, true)
                .await;
        }
        if matches!(case, Case::S14a) {
            // Only a Premium leader may advertise a team.
            owner.admit_premium(id(40), admitted.game_session_id);
            owner.admit_progression_session(&mut admitted).await;
            owner.admit_loop_training(&mut admitted).await;
        }
        let mut offers = if matches!(case, Case::S04b | Case::S04c | Case::S14a | Case::S19) {
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES.to_vec()
        } else {
            owner.offered_capabilities().to_vec()
        };
        offers =
            crate::gameplay_transport::daily_boost::offered(&offers, owner.daily_boost_available());
        if matches!(case, Case::S06) {
            offers = crate::gameplay_transport::appearance_change::offer::offered(
                &offers,
                owner.appearance_available(),
            );
        }
        if matches!(case, Case::P09) {
            offers = crate::gameplay_transport::daily_reward::offered(
                &offers,
                owner.daily_reward_available(),
            );
        }
        if matches!(case, Case::P01) {
            offers = crate::gameplay_transport::charm_progression::offered_for_sources(
                &offers,
                owner.charm_progression_offers_available(),
            );
        }
        if matches!(case, Case::P03) {
            offers = crate::gameplay_transport::prey::offered(&offers, owner.prey_available());
        }
        let capability = match case {
            Case::Add0012 => 12,
            Case::Add0066 => 66,
            Case::Add0083 => 83,
            Case::Add0146 => 146,
            Case::BrowseField => 230,
            Case::DailyBoost | Case::DailyBoostAfterRelog => {
                wire::daily_boost::CAPABILITY_DAILY_BOOST_V1
            }
            Case::DepotDetail | Case::DepotSearch | Case::DepotSearchRollback | Case::E08 => {
                wire::depot_search::CAPABILITY_DEPOT_SEARCH_V1
            }
            Case::E01 | Case::E02 => wire::npc_service::CAPABILITY_NPC_SERVICE_V1,
            Case::E03 => wire::coin_conversion::CAPABILITY_COIN_CONVERSION_V1,
            Case::E05 | Case::E06 => wire::market::CAPABILITY_MARKET_V1,
            Case::E07 => wire::stash::CAPABILITY_STASH_V1,
            Case::E09 => wire::item_view::CAPABILITY_ITEM_EQUIP_DROP_V1,
            Case::E10 | Case::E11 => wire::store::CAPABILITY_STORE_V1,
            Case::HotkeyEquip | Case::HotkeyEquipLeatherHelmet => {
                wire::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_V1
            }
            Case::HotkeyEquipOpenPvp => wire::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1,
            Case::I01 => wire::item_view::CAPABILITY_ITEM_STACK_COUNT_V1,
            Case::I04 => wire::item_inscription::CAPABILITY_ITEM_INSCRIPTION_READ_V1,
            Case::I05 => wire::timed_item::CAPABILITY_TIMED_ITEM_REFUSAL_REVISION_V1,
            Case::I07 => wire::quick_loot::CAPABILITY_QUICK_LOOT_V1,
            Case::I08 | Case::I10 | Case::I11 | Case::I12 | Case::I13 | Case::I14 | Case::I19 => {
                wire::world_object::CAPABILITY_ITEM_USE_V1
            }
            Case::I09 => wire::item_rotate::CAPABILITY_ITEM_ROTATE_V1,
            Case::I15 => wire::item_view::CAPABILITY_ITEM_EQUIP_DROP_V1,
            Case::I17a | Case::I17b | Case::I17c | Case::I17d => {
                wire::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_CARRIED_V1
            }
            Case::M01 => wire::target_move::CAPABILITY_TARGET_MOVE_V1,
            Case::M02 | Case::M05 | Case::M06 | Case::M08 | Case::M09 | Case::M10 => {
                wire::world_map::CAPABILITY_WORLD_MAP_VIEW_V1
            }
            Case::M03 => wire::world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
            Case::P01 => wire::charm_progression::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1,
            Case::P02 => wire::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
            Case::P03 => wire::prey::CAPABILITY_PREY_V1,
            Case::P04 | Case::P05 => wire::task_board::CAPABILITY_TASK_BOARD_V1,
            Case::P09 => wire::daily_reward::CAPABILITY_DAILY_REWARD_ACCESS_V1,
            Case::P10 => wire::rest_status::CAPABILITY_REST_STATUS_V1,
            Case::P11 | Case::P12b | Case::P12c => {
                wire::cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1
            }
            Case::P12a => wire::character_info::CAPABILITY_CHARACTER_INFO_V1,
            Case::P13 => wire::loyalty_skills::CAPABILITY_LOYALTY_SKILLS_V1,
            Case::P14 | Case::P15 => wire::loop_training::CAPABILITY_TRAINING_V1,
            Case::P16 => wire::death_protection::CAPABILITY_DEATH_AND_BLESSINGS_V1,
            Case::P17 => wire::exiva::CAPABILITY_EXIVA_SETTINGS_V1,
            Case::P18
            | Case::ItemForge
            | Case::ItemForgeCommitFault(..)
            | Case::ItemForgeTypedRefusal
            | Case::ItemForgeReceiptReadFailed
            | Case::ItemForgeOutOfReach
            | Case::ItemForgeLegacyOutOfReach
            | Case::ItemForgeCapabilityUnavailable => wire::item_forge::CAPABILITY_ITEM_FORGE_V1,
            Case::P21 => wire::imbuement::CAPABILITY_IMBUE_V1,
            Case::P22a | Case::P22b | Case::P22c => {
                wire::cyclopedia_tracker::CAPABILITY_CYCLOPEDIA_TRACKER_V1
            }
            Case::S01 => wire::party::CAPABILITY_PARTY_V1,
            Case::S02 => wire::party_skull::CAPABILITY_PARTY_SKULL_V1,
            Case::S03 => wire::guild::CAPABILITY_GUILD_V1,
            Case::S04a => wire::vip::CAPABILITY_VIP_V1,
            Case::S04b => wire::chat::private_channel::CAPABILITY_CHAT_PRIVATE_CHANNEL_V1,
            Case::S04c => wire::chat::public_channels::CAPABILITY_CHAT_PUBLIC_CHANNELS_V1,
            Case::S05 => wire::house::CAPABILITY_HOUSE_V1,
            Case::S06 => wire::appearance::CAPABILITY_APPEARANCE_V1,
            Case::S08 => wire::pvp_expert::CAPABILITY_PVP_EXPERT_V1,
            Case::S09 => wire::logout::CAPABILITY_LOGOUT_V1,
            Case::S11 => wire::highscores::CAPABILITY_HIGHSCORES_V1,
            Case::S12 => wire::player_report::CAPABILITY_PLAYER_REPORT_V1,
            Case::S14a => wire::team_finder::CAPABILITY_TEAM_FINDER_LEADER_V1,
            Case::S18 => wire::chat::CAPABILITY_CHAT_V1,
            Case::S19 => wire::player_typing::CAPABILITY_PLAYER_TYPING_V1,
            Case::Store => 154,
        };
        // Use the registry's real prerequisite closure; never manufacture an offer.
        let mut supported = if matches!(case, Case::P22c) {
            super::p22c::CAPS.to_vec()
        } else {
            vec![capability]
        };
        if matches!(case, Case::DailyBoostAfterRelog) {
            supported.push(wire::house_transfer::CAPABILITY_HOUSE_TRANSFER_V1);
        }
        if matches!(case, Case::S08) {
            supported.push(wire::refusal_detail::CAPABILITY_COMMAND_REFUSAL_DETAIL_V1);
        }
        if matches!(case, Case::S09) {
            supported.push(wire::zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1);
        }
        if matches!(case, Case::Add0012) {
            supported.push(wire::item_view::CAPABILITY_ITEM_APPEARANCE_V1);
        }
        if matches!(case, Case::Add0066) {
            supported.extend([12, wire::item_view::CAPABILITY_ITEM_APPEARANCE_V1]);
        }
        if matches!(case, Case::E01 | Case::E02) {
            supported.push(wire::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1);
        }
        if matches!(case, Case::E10) {
            supported.push(wire::store::CAPABILITY_STORE_PURCHASE_HISTORY_V1);
        }
        if matches!(case, Case::E05 | Case::E06 | Case::E07 | Case::E09) {
            supported.push(wire::world_map::CAPABILITY_WORLD_MAP_VIEW_V1);
        }
        if matches!(case, Case::I17c) {
            supported.push(wire::container_tree::CAPABILITY_CONTAINER_TREE_V1);
        }
        if matches!(
            case,
            Case::E03
                | Case::I08
                | Case::I10
                | Case::I11
                | Case::I12
                | Case::I13
                | Case::I14
                | Case::I19
        ) {
            supported.push(wire::world_object::CAPABILITY_WORLD_INTERACTION_V1);
        }
        if matches!(case, Case::E03 | Case::M06 | Case::M08 | Case::M09) {
            supported.push(wire::item_view::CAPABILITY_ITEM_APPEARANCE_V1);
        }
        if matches!(
            case,
            Case::M01 | Case::M02 | Case::M03 | Case::M05 | Case::M06 | Case::M10
        ) {
            supported.push(wire::logout::CAPABILITY_LOGOUT_V1);
        }
        if matches!(case, Case::M05 | Case::M06 | Case::M10) {
            supported.push(wire::world_spatial::CAPABILITY_PACED_MOVEMENT_V1);
        }
        if matches!(case, Case::M06) {
            supported.push(wire::world_object::CAPABILITY_WORLD_INTERACTION_V1);
        }
        if matches!(case, Case::M09) {
            supported.push(wire::world_object::CAPABILITY_WORLD_INTERACTION_V1);
        }
        if matches!(case, Case::M02) {
            supported.push(wire::world_object::CAPABILITY_ITEM_USE_V1);
        }
        if matches!(case, Case::M08) {
            supported.push(wire::world_object::CAPABILITY_WORLD_INTERACTION_V1);
        }
        if matches!(case, Case::P14 | Case::P15 | Case::P21) {
            supported.extend([4, 6, 18]);
        }
        if matches!(case, Case::P15) {
            supported.push(wire::item_view::CAPABILITY_ITEM_APPEARANCE_V1);
        }
        if matches!(case, Case::P21) {
            supported.extend([11, 15, 470, wire::item_view::CAPABILITY_ITEM_APPEARANCE_V1]);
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
            Case::Add0012 => super::add0012::exercise(&h, &owner, admitted).await?,
            Case::Add0066 => super::add0066::exercise(&h, &owner, admitted).await?,
            Case::Add0083 => super::add0083::exercise(&h, &owner, admitted).await?,
            Case::Add0146 => super::add0146::exercise(&h, &owner, admitted).await?,
            Case::BrowseField => super::browse_field::exercise(&h, &owner, &mut admitted).await?,
            Case::DailyBoost => super::daily_boost::exercise(&h, &owner, &mut admitted).await?,
            Case::DailyBoostAfterRelog => {
                super::daily_boost::exercise_relog(&owner, admitted).await?
            }
            Case::DepotDetail => super::depot_search::detail(&h, &owner, &mut admitted).await?,
            Case::DepotSearch | Case::DepotSearchRollback => {
                super::depot_search::exercise(
                    &h,
                    &owner,
                    &mut admitted,
                    matches!(case, Case::DepotSearchRollback),
                )
                .await?
            }
            Case::E01 => super::e01::exercise(&h, &owner, admitted).await?,
            Case::E02 => super::e02::exercise(&h, &owner, admitted).await?,
            Case::E03 => super::e03::exercise(&h, &owner, admitted).await?,
            Case::E05 => super::e05::exercise(&h, &owner, admitted).await?,
            Case::E06 => super::e06::exercise(&h, &owner, admitted).await?,
            Case::E07 => super::e07::exercise(&h, &owner, admitted).await?,
            Case::E08 => super::e08::exercise(&h, &owner, admitted).await?,
            Case::E09 => super::e09::exercise(&h, &owner, admitted).await?,
            Case::E10 => super::e10::exercise(&h, &owner, admitted).await?,
            Case::E11 => super::e11::exercise(&h, &owner, admitted).await?,
            Case::HotkeyEquip => super::hotkey_equip::exercise(&h, &owner, &mut admitted).await?,
            Case::HotkeyEquipLeatherHelmet => {
                super::hotkey_equip::exercise_leather_helmet(&h, &owner, admitted).await?;
            }
            Case::HotkeyEquipOpenPvp => {
                super::hotkey_equip::exercise_open_pvp(&h, &owner, admitted).await?;
            }
            Case::I05 => super::i05::exercise(&h, &owner, admitted).await?,
            Case::I07 => super::i07::exercise(&h, &owner, admitted).await?,
            Case::I15 => super::i15::exercise(&h, &owner, admitted).await?,
            Case::I10 => super::i10::exercise(&h, &owner, admitted).await?,
            Case::I14 => super::i14::exercise(&h, &owner, admitted).await?,
            Case::I01 => super::i01::exercise(&h, &owner, admitted).await?,
            Case::I04 => super::i04::exercise(&h, &owner, admitted).await?,
            Case::I09 => super::i09::exercise(&h, &owner, admitted).await?,
            Case::I08 => super::i08::exercise(&h, &owner, admitted).await?,
            Case::I11 => super::i11::exercise(&h, &owner, admitted).await?,
            Case::I12 => super::i12::exercise(&h, &owner, admitted).await?,
            Case::I19 => super::i19::exercise(&h, &owner, admitted).await?,
            Case::I13 => super::i13::exercise(&h, &owner, admitted).await?,
            Case::I17a => super::i17a::exercise(&h, &owner, admitted).await?,
            Case::I17b => super::i17b::exercise(&h, &owner, admitted).await?,
            Case::I17c => super::i17c::exercise(&h, &owner, admitted).await?,
            Case::I17d => super::i17d::exercise(&h, &owner, admitted).await?,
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
            Case::S01 => super::s01::exercise(&h, &owner, admitted).await?,
            Case::S02 => super::s02::exercise(&h, &owner, admitted).await?,
            Case::S03 => super::s03::exercise(&h, &owner, admitted).await?,
            Case::S04a => super::s04a::exercise(&h, &owner, admitted).await?,
            Case::S04b => super::s04b::exercise(&h, &owner, admitted).await?,
            Case::S04c => super::s04c::exercise(&h, &owner, admitted).await?,
            Case::S05 => super::s05::exercise(&h, &owner, admitted).await?,
            Case::S06 => super::s06::exercise(&h, &owner, admitted).await?,
            Case::S08 => super::s08::exercise(&h, &owner, admitted).await?,
            Case::S09 => super::s09::exercise(&h, &owner, admitted).await?,
            Case::S11 => super::s11::exercise(&h, &owner, admitted).await?,
            Case::S12 => super::s12::exercise(&h, &owner, admitted).await?,
            Case::S14a => super::s14a::exercise(&h, &owner, admitted).await?,
            Case::S18 => super::s18::exercise(&h, &owner, admitted).await?,
            Case::S19 => super::s19::exercise(&h, &owner, admitted).await?,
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
    sqlx::query(
        "INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING",
    )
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

pub(super) async fn open_pvp(h: &Harness) -> TestResult {
    let policy = h.readiness_world_policy_revision().await?;
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,$2)")
        .bind(id(42).as_slice()).bind(&policy).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,$2,2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'ce2e-s02')")
        .bind(id(42).as_slice()).bind(&policy).execute(&h.pool).await?;
    Ok(())
}

pub(super) type Client = oteryn_session::Session<tokio::io::DuplexStream>;
pub(super) const WAIT: std::time::Duration = std::time::Duration::from_secs(10);

pub(super) async fn wait_for_session_events(
    session: &mut Client,
    ready: impl Fn(&Client) -> bool,
) -> TestResult {
    tokio::time::timeout(WAIT, async {
        while !ready(session) {
            session.wait_for_events(WAIT).await?;
        }
        Ok::<_, oteryn_session::SessionError>(())
    })
    .await??;
    Ok(())
}

pub(super) async fn browse_open(
    client: &mut Client,
    position: runtime::inventory::WorldTilePosition,
) -> TestResult<oteryn_client_ui::browse_field::BrowseFieldPanel> {
    use oteryn_client_ui::browse_field::{BrowseFieldPanel, apply_result, open};

    let mut panel = BrowseFieldPanel {
        selected: client.is_selected(wire::browse_field::CAPABILITY_BROWSE_FIELD_V1),
        x: position.x,
        y: position.y,
        floor: position.floor,
        ..Default::default()
    };
    let command = open(&mut panel).ok_or("client browse command")?;
    let reply = send_command(client, &command).await?;
    apply_result(&mut panel, &reply);
    Ok(panel)
}

pub(super) async fn wait_views(
    client: &mut Client,
    ready: impl Fn(&runtime::container_tree::ContainerViews) -> bool,
) -> TestResult<runtime::container_tree::ContainerViews> {
    loop {
        if let Some(views) = client.container_views()
            && ready(views)
        {
            return Ok(views.clone());
        }
        client
            .wait_for_events(std::time::Duration::from_secs(5))
            .await?;
    }
}

pub(super) async fn move_for_player(
    client: &mut Client,
    source: runtime::inventory::ItemHandle,
    destination: runtime::inventory::ItemMoveDestination,
) -> TestResult<&'static str> {
    use runtime::inventory::{self, MoveRequest};
    Ok(inventory::feedback(
        inventory::send(
            client,
            MoveRequest {
                source,
                destination,
                count: None,
            },
        )
        .await?,
    ))
}

pub(super) async fn count_for_item(h: &Harness, sql: &'static str, seed: u8) -> TestResult<i64> {
    Ok(sqlx::query_scalar(sql)
        .bind(id(seed).as_slice())
        .fetch_one(&h.pool)
        .await?)
}

pub(super) async fn send_command(
    client: &mut Client,
    command: &runtime::server_mechanic::ServerMechanicCommand,
) -> TestResult<runtime::server_mechanic::ServerMechanicResponse> {
    Ok(client
        .gated_command(command.capability, command.command_type, &command.payload)
        .await?)
}

pub(super) fn item_ref(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    key: &str,
) -> TestResult<std::num::NonZeroU32> {
    owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", key, "definition-r1"))
        .ok_or_else(|| format!("No definition ref for {key}").into())
}

pub(super) async fn use_carried(
    client: &mut Client,
    handle: runtime::inventory::ItemHandle,
) -> TestResult<String> {
    use runtime::world_interaction::{Action, Command, Target, send};
    Ok(send(
        client,
        &Command {
            target: Target::Item(handle),
            action: Action::Use,
            selection: None,
        },
    )
    .await?)
}

pub(super) async fn wait_inventory(
    client: &mut Client,
    ready: impl Fn(&runtime::inventory::CharacterInventory) -> bool,
) -> TestResult {
    loop {
        if client.inventory().is_some_and(&ready) {
            return Ok(());
        }
        client
            .wait_for_events(std::time::Duration::from_secs(5))
            .await?;
    }
}

pub(super) async fn reward_bag_case(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    bag: &'static str,
) -> TestResult {
    use super::super::item_forge_fixtures::support::seed_items;
    use oteryn_gameplay_items::reward_bag::{reward_bag_conversion, reward_bag_draw};

    seed_items(h, &[(90, bag, 1, 0), (91, bag, 1, 0)]).await?;
    let reference = item_ref(owner, bag)?;
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native content")?;
    let index = native.item_index().ok_or("native item index")?;
    let definition = crate::gameplay_transport::item_look::typed_definition(index, reference)
        .ok_or("reward bag definition")?;
    let draw = reward_bag_draw(
        *admitted.game_session_id.as_bytes(),
        admitted.continuity.next_command_id,
        id(90),
    );
    let reward = reward_bag_conversion(native, &definition, draw).ok_or("reachable bag reward")?;
    let expected: Vec<_> = reward
        .outputs
        .iter()
        .map(|(definition, quantity)| Ok((item_ref(owner, &definition.production_key)?, *quantity)))
        .collect::<TestResult<_>>()?;

    with_step_peer(owner, admitted, async |mut client| {
        let inventory = client.inventory().ok_or("initial backpack")?;
        // Backpack rows are newest-first, while the draw fixture uses the older seed.
        let mut handles = inventory.entries.iter().rev().filter(|entry| entry.item_definition_ref == reference).map(|entry| entry.handle);
        let first = handles.next().ok_or("first bag")?;
        let second = handles.next().ok_or("second bag")?;
        assert!(handles.next().is_none());
        assert_eq!(use_carried(&mut client, first).await?, "Use: completed");
        wait_inventory(&mut client, |inventory| inventory.entries.iter().all(|entry| entry.handle != first)).await?;
        let inventory = client.inventory().ok_or("updated backpack")?;
        for (definition, quantity) in &expected {
            assert_eq!(inventory.entries.iter().filter(|entry| entry.item_definition_ref == *definition).map(|entry| entry.count.get()).sum::<u32>(), *quantity);
        }
        let outputs: serde_json::Value = sqlx::query_scalar("SELECT outputs FROM game_item_craft_records")
            .fetch_one(&h.pool).await?;
        let outputs = outputs.as_array().ok_or("durable reward outputs")?;
        assert_eq!(outputs.len(), reward.outputs.len());
        for (output, (definition, quantity)) in outputs.iter().zip(&reward.outputs) {
            assert_eq!(output["key"], definition.production_key);
            assert_eq!(output["count"], *quantity);
        }
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND quantity=0 AND lifecycle=2", 90).await?, 1);

        // Reuse the capacity refusal from the server reward-bag fixture. The
        // second bag's current client handle remains visible while capacity falls.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
        assert_eq!(sqlx::query("UPDATE game_character_progression_state SET level=1 WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).execute(&mut *tx).await?.rows_affected(), 1);
        tx.commit().await?;
        let ballast: Vec<_> = (100..107).map(|seed| (seed, "oteryn:item.tibia.i43872", 1, 0)).collect();
        seed_items(h, &ballast).await?;
        assert_eq!(use_carried(&mut client, second).await?, "Use: not possible");
        assert!(client.inventory().ok_or("backpack after refusal")?.entries.iter().any(|entry| entry.handle == second && entry.item_definition_ref == reference));
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid", 91).await?, 1);
        assert_eq!(count(h, "SELECT count(*) FROM game_item_craft_records").await?, 1);
        Ok(())
    }).await
}

pub(super) async fn equip_for_player(
    client: &mut Client,
    definition: std::num::NonZeroU32,
) -> TestResult<&'static str> {
    use oteryn_client_ui::hotkey_equip::{
        HotkeyEquipPanel, apply_result, control_request, outcome_label,
    };

    let mut panel = HotkeyEquipPanel {
        selected: client.is_selected(wire::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_V1),
        item_definition: definition.get(),
        ..Default::default()
    };
    let command = control_request(&mut panel).ok_or("client hotkey command")?;
    let reply = send_command(client, &command).await?;
    if let Some(notice) = apply_result(&mut panel, &reply) {
        return Ok(notice);
    }
    Ok(outcome_label(panel.outcome.ok_or("hotkey outcome")?))
}

pub(super) async fn sell_offer(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    expired: bool,
) -> TestResult {
    use oteryn_client_ui::market::{
        Intent, MarketPanel, MarketView, apply_result, request, row_text,
    };
    use runtime::market::{market::CAPABILITY_MARKET_V1, send};

    let coin = "oteryn:item.tibia.i3031";
    let definition = item_ref(owner, coin)?;
    super::super::item_forge_fixtures::support::seed_items(h, &[(90, coin, 1, 0)]).await?;
    let offer = id(190);
    let life = crate::durability::market::LIFETIME_US;
    let created = if expired {
        1
    } else {
        i64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_micros(),
        )?
    };
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_market_books VALUES (encode($1,'hex')::uuid,$2)")
        .bind(id(42).as_slice())
        .bind(coin)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_market_offers(offer_id,world_id,definition_key,definition_revision,side,account_id,character_id,piece_price,amount,remaining,created_at_us,expires_at_us,state,escrow_gold,held_credit_gold,inbox_reservation)
        SELECT encode($1,'hex')::uuid,world_id,$2,'definition-r1',2,account_id,character_id,1,1,1,$3,$4,1,0,0,1 FROM game_character_roots WHERE character_id=encode($5,'hex')::uuid")
        .bind(offer.as_slice()).bind(coin).bind(created).bind(created+life).bind(id(41).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_inbox_counters(character_id,market_reserved) VALUES(encode($1,'hex')::uuid,1)
        ON CONFLICT (character_id) DO UPDATE SET market_reserved=1")
        .bind(id(41).as_slice()).execute(&mut *tx).await?;
    sqlx::query(
        "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(90).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_item_market_escrow_locations VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1)")
        .bind(id(90).as_slice()).bind(id(42).as_slice()).bind(offer.as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;

    with_step_peer(owner, admitted, async |mut client| {
        let mut panel = MarketPanel { selected: client.is_selected(CAPABILITY_MARKET_V1), ..Default::default() };
        if !expired {
            let own = request(&mut panel, Intent::OwnOffers).ok_or("own offers command")?;
            assert!(apply_result(&mut panel, &send(&mut client, &own).await?));
            assert_eq!(panel.view, MarketView::Own);
            assert_eq!(panel.rows.len(), 1);
            assert_eq!(panel.rows[0].offer, offer);
            panel.selected_offer = Some(offer);
            let cancel = request(&mut panel, Intent::CancelOffer).ok_or("cancel command")?;
            assert!(apply_result(&mut panel, &send(&mut client, &cancel).await?));
            assert_eq!(panel.feedback, Some("The server confirmed the market request"));
        }
        if expired {
            // The first look finds the offer run out and asks the World worker to close it.
            let history = request(&mut panel, Intent::History).ok_or("first history command")?;
            assert!(apply_result(&mut panel, &send(&mut client, &history).await?));
            owner.run_market_jobs().await;
        }
        let history = request(&mut panel, Intent::History).ok_or("history command")?;
        assert!(apply_result(&mut panel, &send(&mut client, &history).await?));
        assert_eq!(panel.view, MarketView::History);
        assert_eq!(panel.rows.len(), 1);
        let row = &panel.rows[0];
        assert_eq!((row.offer, row.state), (offer, 2));
        let occurred: i64 = sqlx::query_scalar(
            "SELECT occurred_at_us FROM game_market_history WHERE offer_id=encode($1,'hex')::uuid",
        ).bind(offer.as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(row.occurred_at_us, Some(occurred));
        let date = oteryn_client_ui::house::format_ownership_date(occurred / 1000);
        assert_eq!(row_text(row), format!("Item {definition} · sell · amount 1 · price 1 · total 1 · {date}"));

        panel.selected_offer = Some(offer);
        let cancel = request(&mut panel, Intent::CancelOffer).ok_or("closed offer cancellation")?;
        assert!(!apply_result(&mut panel, &send(&mut client, &cancel).await?));
        assert_eq!(panel.feedback, Some("Market refused: offer is no longer available"));
        assert_eq!(panel.rows.len(), 1);
        let state: i16 = sqlx::query_scalar("SELECT state FROM game_market_offers WHERE offer_id=encode($1,'hex')::uuid")
            .bind(offer.as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(state, if expired { 4 } else { 3 });
        assert_eq!(count(h, "SELECT count(*) FROM game_item_market_escrow_locations").await?, 0);
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_item_character_inbox_locations WHERE item_instance_id=encode($1,'hex')::uuid", 90).await?, 1);
        Ok(())
    }).await
}

pub(super) async fn banker(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<runtime::npc_shop::EntityRef> {
    use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
    use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
    use crate::gameplay_transport::npc_talk::NpcTalkBook;

    let catalogue = NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?;
    let model = catalogue.service_model_for_project().map_err(debug)?;
    owner
        .states
        .chat
        .install_npc_talk(std::sync::Arc::new(NpcTalkBook::from_model(&model)));
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Fixture Hero", owner.owner_now());
    owner.states.chat.set_npc_service(admitted.game_session_id);

    let mut world = owner.runtime.lock().await;
    let position = world
        .read_actor_position(admitted.runtime_actor.ok_or("bank customer")?)
        .map_err(debug)?
        .position();
    world
        .place_npcs(
            &NpcPlacementTable {
                npcs: vec![NpcPlacements {
                    key: "oteryn:npc.paulie".into(),
                    placements: vec![NpcPlacement {
                        floor: -i8::try_from(position.floor)?,
                        x: u16::try_from(position.x + 1)?,
                        y: u16::try_from(position.y)?,
                        direction: MovementFacing::South,
                    }],
                }],
            },
            |_| true,
            true,
        )
        .map_err(debug)?;
    let npc = world
        .visible_entities()
        .npcs
        .first()
        .copied()
        .ok_or("placed banker")?;
    Ok(runtime::npc_shop::EntityRef {
        identity: npc.actor.placement_identity(),
        generation: npc.generation,
    })
}

pub(super) async fn npc_line(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    client: &mut Client,
    panel: &mut oteryn_client_ui::npc_dialogue::DialoguePanel,
    npc: runtime::npc_shop::EntityRef,
    input: &str,
) -> TestResult {
    // One semantic second per message stays clear of the server's sliding talk window.
    owner.states.test_owner_time.store(
        owner.owner_now().get() + oteryn_gameplay_npc::npc_command::RATE_WINDOW_MICROS + 1,
        std::sync::atomic::Ordering::Relaxed,
    );
    let intent = panel.request(npc, input).ok_or("NPC input")?;
    let result = runtime::npc_dialogue::send_talk(client, &intent).await?;
    panel.result(result);
    assert_eq!(
        result,
        runtime::npc_shop::NpcIntentDisposition::Ok,
        "{input}"
    );
    loop {
        for event in client
            .wait_for_events(std::time::Duration::from_secs(5))
            .await?
        {
            if let oteryn_session::SessionEvent::NpcConversation(update) = event {
                panel.apply(update.value);
                return Ok(());
            }
        }
    }
}

pub(super) fn carried_handle(
    client: &Client,
    definition: std::num::NonZeroU32,
) -> TestResult<runtime::inventory::ItemHandle> {
    client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == definition)
        })
        .map(|entry| entry.handle)
        .ok_or_else(|| format!("No carried item for definition {definition}").into())
}

pub(super) async fn use_on_carried(
    client: &mut Client,
    source: runtime::inventory::ItemHandle,
    target: runtime::inventory::ItemHandle,
) -> TestResult<String> {
    use runtime::world_interaction::{Action, Command, Target, send};
    Ok(send(
        client,
        &Command {
            target: Target::Item(target),
            action: Action::UseOn(source),
            selection: None,
        },
    )
    .await?)
}

pub(super) async fn wait_vitals(
    client: &mut Client,
    ready: impl Fn(&oteryn_session::ActorVitals) -> bool,
) -> TestResult {
    loop {
        if client.actor_vitals().is_some_and(&ready) {
            return Ok(());
        }
        client
            .wait_for_events(std::time::Duration::from_secs(5))
            .await?;
    }
}

pub(super) async fn tracker_add(
    session: &mut Client,
    panel: &mut oteryn_client_ui::cyclopedia_tracker::CyclopediaTrackerPanel,
    key: &str,
    expected: runtime::CommandStatus,
) -> TestResult {
    use oteryn_client_ui::cyclopedia_tracker as ui;

    panel.creature_key = key.into();
    let command = ui::request(panel, ui::Intent::Add).ok_or("tracker add command")?;
    let result = runtime::raw_feature::send(session, &command).await?;
    assert_eq!(result.status, expected);
    assert_eq!(
        ui::apply_result(panel, &result),
        expected == runtime::CommandStatus::Accepted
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
    session: &mut Client,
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
    session: &mut Client,
    panel: &mut oteryn_client_ui::task_board::TaskBoardPanel,
    intent: oteryn_client_ui::task_board::FullIntent,
) -> TestResult<bool> {
    use oteryn_client_ui::task_board as ui;

    let command = ui::full_request(panel, intent).ok_or("Task Board command")?;
    let result = runtime::raw_feature::send(session, &command).await?;
    assert_eq!(result.status, runtime::CommandStatus::Accepted);
    Ok(ui::apply_full_result(panel, &result))
}

pub(super) fn object_pose(
    session: &Client,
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
    session: &Client,
    position: oteryn_session::ActorPosition,
) -> TestResult<runtime::world_interaction::Command> {
    use super::super::autowalk_fixtures;
    use runtime::world_interaction as interaction;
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
    super::super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "native-client-vertical",
        if matches!(case, 0 | 3) {
            super::super::kill_reward_e2e_fixtures::scenario_thread::LARGE_STACK_BYTES
        } else {
            super::super::kill_reward_e2e_fixtures::scenario_thread::DEFAULT_STACK_BYTES
        },
        move || {
            run(async move |admin| {
                super::super::vertical_move_fixtures::client_scenario(
                admin, case, async |h, owner, mut admitted, spell| {
                    Some(async {
                        admitted.first_entry = FirstEntryOutcome::Positioned;
                        let fence = super::super::death_ml_loss_composed_fixtures::current_fence(
                            owner, admitted.game_session_id,
                        ).await?;
                        admitted.item_fence = Some(fence.item_fence());
                        if matches!(case, 0 | 3) {
                            // Pre-positioned Levitate and Magic Rope actors skip first-entry tracking.
                            assert!(owner.track_restored(
                                admitted.game_session_id,
                                admitted.runtime_actor.ok_or("vertical spell caster")?,
                                &crate::gameplay_transport::last_position::AdmissionPosition::FirstLogin,
                                fence,
                            ));
                        }
                        let capabilities: &[u32] = if matches!(case, 0 | 3) {
                            &[4, 6, 21, 608]
                        } else {
                            &[3, 4, 6, 21, 608]
                        };
                        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                            owner.offered_capabilities(), capabilities,
                        ).ok_or("vertical spell client capabilities")?;
                        assert!(admitted.continuity.selected_capabilities.contains(608));
                        with_step_peer(owner, admitted, async |mut session| {
                            let start = session.world_spatial().actor_position;
                            let mana = session.actor_vitals().ok_or("caster vitals")?.mana;
                            let invalid = runtime::spell::parameter_cast(spell, Some("sideways".into())).ok_or("invalid-direction cast")?;
                            let result = runtime::raw_feature::send(&mut session, &invalid).await?;
                            assert_eq!(result.status, runtime::CommandStatus::Rejected);
                            let (message, _) = spell_feedback(&mut session)?;
                            assert_eq!(message, refusal);
                            assert_eq!(session.world_spatial().actor_position, start);
                            assert_eq!(session.actor_vitals().ok_or("retained caster vitals")?.mana, mana);

                            let command = runtime::spell::parameter_cast(spell, parameter.map(str::to_owned)).ok_or("vertical cast")?;
                            let result = runtime::raw_feature::send(&mut session, &command).await?;
                            assert_eq!(result.status, runtime::CommandStatus::Accepted);
                            let (_, cue) = spell_feedback(&mut session)?;
                            assert!(matches!(cue, Some(runtime::item_effects::PresentationEventKind::MagicEffect { effect_id: 11, .. })));
                            if matches!(case, 0 | 3) {
                                let remaining = mana.checked_sub(mana_cost).ok_or("fixture mana")?;
                                tokio::time::timeout(std::time::Duration::from_secs(20), async {
                                    loop {
                                        let at = session.world_spatial().actor_position;
                                        if (at.x, at.y, at.floor) == destination
                                            && session.actor_vitals().is_some_and(|vitals| vitals.mana == remaining)
                                        {
                                            return Ok::<_, oteryn_session::SessionError>(());
                                        }
                                        session.service_liveness(std::time::Duration::from_millis(20)).await?;
                                    }
                                }).await.map_err(|_| "timed out waiting for the vertical cast position and mana")??;
                            } else {
                                session.service_liveness(std::time::Duration::from_millis(50)).await?;
                            }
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
    session: &mut Client,
) -> TestResult<(String, Option<runtime::item_effects::PresentationEventKind>)> {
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
    session: &Client,
    position: oteryn_session::ActorPosition,
    appearance: u16,
) -> TestResult<runtime::world_interaction::Command> {
    let mut command = object_use(session, position)?;
    command.action = runtime::world_interaction::Action::UseOn(carried_handle_by_appearance(
        session, appearance,
    )?);
    Ok(command)
}

pub(super) fn carried_handle_by_appearance(
    session: &Client,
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
    session: &Client,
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
        Client,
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
                with_step_peer(&owner, admitted, async |mut peer| {
                    let mut panel = WheelPanel { selected: true, ..Default::default() };
                    assert_eq!(wheel_action(&mut peer, &mut panel, Intent::Refresh, 159).await?, runtime::CommandStatus::Accepted);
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
    session: &mut Client,
    panel: &mut oteryn_client_ui::wheel_allocation::WheelPanel,
    intent: oteryn_client_ui::wheel_allocation::Intent,
    occurrence: u8,
) -> TestResult<runtime::CommandStatus> {
    use oteryn_client_ui::wheel_allocation as ui;
    let command = ui::request(panel, intent, id(occurrence)).ok_or("Wheel panel command")?;
    let response = runtime::wheel_allocation::send(session, &command).await?;
    assert!(ui::apply_result(panel, &response), "wheel and atelier view");
    assert!(panel.synchronized);
    Ok(response.status)
}
