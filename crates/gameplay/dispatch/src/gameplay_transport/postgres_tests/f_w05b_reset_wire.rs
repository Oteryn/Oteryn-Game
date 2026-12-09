use super::house_transfer_fixtures::RecoverySource;
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::quest_world_callbacks_fixtures::boxed_quest_connection;
use super::quest_world_callbacks_fixtures::wire;
use super::*;
use crate::foundation::{
    AuthenticatedTransportRefV1, ChannelId, FoundationProtocolError, MovementLocalPosition, WorldId,
};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ConnectionEnd, ControlLossResult, FreshAdmissionAuthority, ResumeAttempt,
};
use crate::gameplay_transport::tcp_tls::write_frame;
use crate::map::{boot, overlay::TilePos};
use crate::native_admission_source::account_characters::{EpochFence, FenceUnusable};
use oteryn_gameplay_world_change::daily::DailyWorldChanges;
use oteryn_protocol_oteryn::world_event::{
    COMMAND_TYPE_WORLD_EVENT_QUERY, decode_world_event_state,
};
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
    encode_step_intent, encode_step_result,
};
use oteryn_protocol_oteryn::{ClientCommandValue, encode_client_command};
use oteryn_world_bundle::{bundle, layers::Layer, sector};
use std::collections::BTreeMap;

#[allow(
    clippy::duplicate_mod,
    reason = "the reset fixture has a private mount in the world-event tests; reuse it without editing that fixture"
)]
#[path = "support/world_event/reset_fixture.rs"]
mod reset_fixture;

const START: TilePos = TilePos {
    x: 100,
    y: 100,
    floor: -7,
};
// Crystal 201189f8 nightmare_isles.lua:5-9 and TibiaWiki Nightmare Isles
// Mini World Change 76248@891482, the return goes to the selected city.
const NIGHTMARE: [(&str, u16, u16); 3] = [
    ("nightmare_isle/ankrahmun-north", 33255, 32678),
    ("nightmare_isle/darashia-north", 33215, 32273),
    ("nightmare_isle/darashia-west", 33032, 32400),
];

// Crystal 201189f8 fury_gates.lua:5-15,40-65 and TibiaWiki Fury Gates Mini
// World Change 76237@1099676. The city return has no entrance eligibility check.
const FURY_RETURNS: [(u16, u16); 10] = [
    (32680, 31720),
    (33269, 32841),
    (32263, 31848),
    (33304, 32371),
    (33221, 31923),
    (32575, 31981),
    (32348, 32693),
    (32530, 32712),
    (32265, 32164),
    (32834, 32082),
];

// Crystal 201189f8 nightmare_isles.lua:75-119.
const NIGHTMARE_LADDERS: [(u16, u16, u16, i8); 16] = [
    (64103, 33475, 32641, 10),
    (64104, 33473, 32647, 9),
    (64105, 33463, 32585, 8),
    (64106, 33457, 32580, 8),
    (64107, 33422, 32582, 8),
    (64108, 33430, 32600, 10),
    (64109, 33420, 32604, 10),
    (64120, 33446, 32616, 11),
    (64121, 33460, 32632, 10),
    (64122, 33429, 32626, 10),
    (64123, 33425, 32633, 8),
    (64124, 33435, 32631, 8),
    (64125, 33478, 32621, 10),
    (64126, 33484, 32629, 8),
    (64127, 33452, 32617, 11),
    (64128, 33419, 32589, 10),
];

const fn position(x: i32, y: i32, floor: i16) -> MovementLocalPosition {
    MovementLocalPosition { x, y, floor }
}

fn gate_map(
    changes: DailyWorldChanges,
    world: WorldId,
    channel: ChannelId,
) -> TestResult<boot::BundleWorld> {
    let (bytes, mut pins) = boot::tests::bundle();
    let mut data = bundle::read(&bytes)?;
    data.manifest.palette.truncate(1);
    data.manifest.palette.push(bundle::PaletteEntry {
        key: "oteryn:terrain.tibia.i100".into(),
        family: bundle::Family::Terrain,
        id: 1,
        terrain: Some(bundle::Terrain {
            kind: bundle::TerrainKind::Common,
            walkable: None,
            ground_speed: None,
            blocks_projectile: None,
        }),
    });
    data.manifest.world = bundle::Extent {
        min_x: 98,
        min_y: 99,
        max_x: 33499,
        max_y: 32842,
        floors: vec![-13, -11, -10, -9, -8, -7],
    };
    let ground = |x, y| sector::Tile {
        x,
        y,
        flags: 0,
        house: 0,
        zones: vec![],
        items: vec![sector::Item {
            palette: 0,
            depth: 0,
            attrs: Default::default(),
        }],
    };
    let gate = |x, y, action, unique| {
        let mut tile = ground(x, y);
        tile.items.push(sector::Item {
            palette: 1,
            depth: 0,
            attrs: sector::Attrs {
                action,
                unique,
                ..Default::default()
            },
        });
        tile
    };
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (x, y) in [(100, 100), (101, 100), (101, 101), (99, 99), (100, 99)]
        .into_iter()
        .chain(NIGHTMARE.map(|(_, x, y)| (x, y)))
        .chain(FURY_RETURNS)
        .flat_map(|(x, y)| [(x, y), (x + 1, y)])
    {
        groups
            .entry((-7, y / 32, x / 32))
            .or_default()
            .push(ground(x, y));
    }
    groups.entry((-7, 3, 3)).or_default().extend([
        gate(99, 100, Some(9710), None),
        gate(100, 101, Some(9715), None),
    ]);
    groups
        .entry((-8, 32616 / 32, 33497 / 32))
        .or_default()
        .extend([ground(33497, 32616), ground(33498, 32616)]);
    groups
        .entry((-13, 31786 / 32, 33290 / 32))
        .or_default()
        .extend([ground(33290, 31786), ground(33291, 31786)]);
    // Place each ladder one tile west of the previous landing so one actor can
    // exercise all selector IDs through ordinary movement in the same epoch.
    let mut predecessor = (99, 100, 7);
    for (action, x, y, floor) in NIGHTMARE_LADDERS {
        let source = (predecessor.0 - 1, predecessor.1, predecessor.2);
        groups
            .entry((-source.2, source.1 / 32, source.0 / 32))
            .or_default()
            .push(gate(source.0, source.1, Some(action), None));
        groups
            .entry((-floor, y / 32, x / 32))
            .or_default()
            .push(ground(x, y));
        predecessor = (x, y, floor);
    }
    let sectors: Vec<_> = groups
        .into_iter()
        .map(|((floor, sy, sx), mut tiles)| {
            tiles.sort_by_key(|tile| (tile.y, tile.x));
            tiles.dedup_by_key(|tile| (tile.y, tile.x));
            bundle::Sector {
                floor,
                sx,
                sy,
                tiles,
            }
        })
        .collect();
    let layer = |key: &str, tiles| Layer {
        key: key.into(),
        palette: data.manifest.palette.clone(),
        sectors: vec![bundle::Sector {
            floor: -7,
            sx: 3,
            sy: 3,
            tiles,
        }],
    };
    let mut layers = vec![layer(changes.fury_exit, vec![ground(101, 101)])];
    // Crystal 201189f8 nightmare_isles.lua:58-73 binds the three entrance UIDs.
    for ((key, _, _), (x, uid)) in
        NIGHTMARE
            .into_iter()
            .zip([(99, 64001), (100, 64002), (101, 64003)])
    {
        layers.push(layer(
            key,
            vec![
                gate(x, 99, None, Some(uid)),
                gate(101, 100, None, Some(35020)),
            ],
        ));
    }
    layers.sort_by(|a, b| a.key.cmp(&b.key));
    let bytes = oteryn_world_bundle::writer::write_with_layers(
        &data.manifest,
        &sectors,
        &Default::default(),
        &Default::default(),
        &layers,
    )?;
    pins.digest = bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    let checked = boot::check(
        bytes,
        boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: START,
        },
    )
    .map_err(debug)?;
    checked
        .compose_epoch_admitted_layers(
            changes.reset_epoch,
            &changes.layers(),
            &changes.exit_layers(),
        )
        .map_err(debug)?
        .boot(world, channel, |_| None)
        .map_err(debug)
}

#[test]
fn f_w05b_committed_nightmare_rotations_publish_epoch_and_route_the_wire_return() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("f-w05b-reset-wire", || {
        for (epoch, variant, fury_active) in [
            (1, NIGHTMARE[1], false),
            (4, NIGHTMARE[2], true),
            (5, NIGHTMARE[0], false),
        ] {
            let (key, x, y) = variant;
            run(async |admin| {
                rotation(
                    admin,
                    epoch,
                    key,
                    fury_active,
                    &[(StepDirection::East, position(i32::from(x), i32::from(y), 7))],
                )
                .await
            })?;
        }
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w05b_committed_nightmare_rotations_publish_epoch_and_route_the_wire_return"
        );
        Ok(())
    })
}

#[test]
fn f_w05b_closed_fury_day_allows_return_and_open_day_enforces_requirements() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("f-w05b-fury-admission", || {
        run(async |admin| {
            rotation(
                admin,
                2,
                NIGHTMARE[1].0,
                false,
                &[
                    (StepDirection::West, position(99, 100, 7)),
                    (StepDirection::East, position(100, 100, 7)),
                    (StepDirection::South, position(32265, 32164, 7)),
                ],
            )
            .await
        })?;
        run(async |admin| {
            rotation(
                admin,
                4,
                NIGHTMARE[2].0,
                true,
                &[
                    (StepDirection::West, position(100, 100, 7)),
                    (StepDirection::South, position(33269, 32841, 7)),
                ],
            )
            .await
        })?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w05b_closed_fury_day_allows_return_and_open_day_enforces_requirements"
        );
        Ok(())
    })
}

#[test]
fn f_w05b_nightmare_placements_stop_teleporting_when_their_layer_is_no_longer_selected()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("f-w05b-nightmare-selection", || {
        run(async |admin| {
            rotation(
                admin,
                1,
                NIGHTMARE[1].0,
                false,
                &[(StepDirection::North, position(33497, 32616, 8))],
            )
            .await
        })?;
        run(async |admin| {
            rotation(
                admin,
                5,
                NIGHTMARE[0].0,
                false,
                &[(StepDirection::North, position(100, 99, 7))],
            )
            .await
        })?;
        for (epoch, variant, direction) in [
            (5, NIGHTMARE[0].0, StepDirection::West),
            (3, NIGHTMARE[2].0, StepDirection::East),
        ] {
            run(async |admin| {
                rotation(
                    admin,
                    epoch,
                    variant,
                    false,
                    &[
                        (StepDirection::North, position(100, 99, 7)),
                        (direction, position(33497, 32616, 8)),
                    ],
                )
                .await
            })?;
        }
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w05b_nightmare_placements_stop_teleporting_when_their_layer_is_no_longer_selected"
        );
        Ok(())
    })
}

#[test]
fn f_w05b_each_nightmare_ladder_lands_on_its_donor_coordinates_and_floor() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("f-w05b-nightmare-ladders", || {
        let mut steps = vec![(StepDirection::West, position(99, 100, 7))];
        steps.extend(NIGHTMARE_LADDERS.map(|(_, x, y, floor)| {
            (
                StepDirection::West,
                position(i32::from(x), i32::from(y), i16::from(floor)),
            )
        }));
        run(async |admin| rotation(admin, 1, NIGHTMARE[1].0, false, &steps).await)?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w05b_each_nightmare_ladder_lands_on_its_donor_coordinates_and_floor"
        );
        Ok(())
    })
}

#[test]
fn f_w05b_every_fury_city_return_uses_the_committed_daily_destination() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("f-w05b-fury-returns", || {
        // Ordered as the donor city table. The pinned World selects one city
        // on each listed real reset, including days its entrance is closed.
        let choices = [
            (1, 1, false),
            (4, 2, true),
            (6, 0, true),
            (21, 1, true),
            (31, 2, true),
            (7, 0, false),
            (11, 0, false),
            (8, 2, true),
            (2, 1, false),
            (3, 2, false),
        ];
        for ((epoch, nightmare, fury_active), (x, y)) in choices.into_iter().zip(FURY_RETURNS) {
            run(async |admin| {
                rotation(
                    admin,
                    epoch,
                    NIGHTMARE[nightmare].0,
                    fury_active,
                    &[(
                        StepDirection::South,
                        position(i32::from(x), i32::from(y), 7),
                    )],
                )
                .await
            })?;
        }
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w05b_every_fury_city_return_uses_the_committed_daily_destination"
        );
        Ok(())
    })
}

async fn rotation(
    admin: String,
    epoch: u64,
    variant: &str,
    fury_active: bool,
    steps: &[(StepDirection, MovementLocalPosition)],
) -> TestResult {
    rotation_with_intent(admin, epoch, variant, fury_active, GateIntent::Steps(steps)).await
}

enum GateIntent<'a> {
    Steps(&'a [(StepDirection, MovementLocalPosition)]),
    LoseReply,
    RetireAtPreflight,
    FuryEligibility(FuryEligibility),
}

#[derive(Clone, Copy)]
struct FuryEligibility {
    level: u32,
    promoted: bool,
    premium: bool,
    destination: MovementLocalPosition,
}

#[test]
fn f_w05b_fury_entry_requires_current_premium_promotion_and_level_sixty() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("f-w05b-fury-eligibility", || {
        // Crystal 201189f8 fury_gates.lua:40-60 and TibiaWiki Fury Gates
        // Mini World Change 76237@1099676 describe all three requirements.
        for (level, promoted, premium, destination) in [
            (59, true, true, position(100, 100, 7)),
            (60, false, true, position(100, 100, 7)),
            (60, true, false, position(100, 100, 7)),
            (60, true, true, position(33290, 31786, 13)),
            (61, true, true, position(33290, 31786, 13)),
        ] {
            let eligibility = FuryEligibility {
                level,
                promoted,
                premium,
                destination,
            };
            run(async |admin| {
                rotation_with_intent(
                    admin,
                    4,
                    NIGHTMARE[2].0,
                    true,
                    GateIntent::FuryEligibility(eligibility),
                )
                .await
            })?;
        }
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w05b_fury_entry_requires_current_premium_promotion_and_level_sixty"
        );
        Ok(())
    })
}

#[test]
fn f_w05b_lost_gate_reply_resumes_at_the_winning_arrival_and_fences_the_old_transport() -> TestResult
{
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("f-w05b-gate-recovery", || {
        run(async |admin| {
            rotation_with_intent(admin, 1, NIGHTMARE[1].0, false, GateIntent::LoseReply).await
        })?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w05b_lost_gate_reply_resumes_at_the_winning_arrival_and_fences_the_old_transport"
        );
        Ok(())
    })
}

#[test]
fn f_w05b_reset_retirement_fences_an_in_flight_gate_step_and_its_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run("f-w05b-gate-reset-race", || {
        run(async |admin| {
            rotation_with_intent(
                admin,
                2,
                NIGHTMARE[1].0,
                false,
                GateIntent::RetireAtPreflight,
            )
            .await
        })?;
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w05b_reset_retirement_fences_an_in_flight_gate_step_and_its_replay"
        );
        Ok(())
    })
}

async fn rotation_with_intent(
    admin: String,
    epoch: u64,
    variant: &str,
    fury_active: bool,
    intent: GateIntent<'_>,
) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "w05b_reset_wire", true, false).await?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let channel = ChannelId::decode(&id(43)).map_err(debug)?;
    let (controller, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            world,
            Some(include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            )),
        );
    let room = pin.qualified_room();
    let generation = controller.active().ok_or("active native generation")?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;

    let recovering = matches!(intent, GateIntent::LoseReply);
    let (changes, assignment) = if recovering {
        // The recovery peer issues composition-owned admission evidence.
        // Install the matching claims used by the existing resume fixture.
        super::house_transfer_fixtures::prepare_owned_session(&h).await?;
        (
            oteryn_gameplay_world_change::daily::roll_calendar(world.as_bytes(), epoch, 6, 13),
            1,
        )
    } else {
        h.root
            .t94_initialize(
                &authority,
                "oteryn:game:primary",
                &mut TestEpochFence::default(),
            )
            .await?;
        h.root
            .t94_start_world(
                &authority,
                world,
                &Default::default(),
                "oteryn:game:primary",
            )
            .await?;
        sqlx::query(
            "CREATE FUNCTION w05b_fixture_clock() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             NEW.activated_at = TIMESTAMPTZ '2026-06-13 06:00 Europe/Berlin'
                 + (NEW.reset_epoch::integer - 1) * interval '1 day';
             NEW.reset_month = to_char((NEW.activated_at AT TIME ZONE 'Europe/Berlin') - interval '6 hours', 'YYYY-MM');
             RETURN NEW;
         END $$",
        )
        .execute(&h.pool)
        .await?;
        sqlx::query(
            "CREATE TRIGGER w05b_fixture_clock BEFORE INSERT ON game_world_reset_epochs
         FOR EACH ROW EXECUTE FUNCTION w05b_fixture_clock()",
        )
        .execute(&h.pool)
        .await?;
        reset_fixture::reset_epochs(&h, &authority, room, world, channel, epoch)
            .await
            .map_err(|error| format!("world reset to epoch {epoch}: {error:?}"))?;
        assert_eq!(h.root.active_world_event_epoch(world).await?, Some(epoch));
        let changes = h.root.world_change_snapshot(world, epoch).await?;
        let offset = u8::try_from(epoch)?;
        let expected_day = if offset <= 18 {
            (6, 12 + offset)
        } else {
            (7, offset - 18)
        };
        assert_eq!(
            h.root.world_change_calendar(world, epoch).await?,
            expected_day
        );
        assert_eq!(changes.grimvale_full_moon, expected_day.1 == 13);
        assert_eq!(changes.nightmare_isles, variant);
        assert_eq!(changes.fury_gates.is_some(), fury_active);
        if epoch > 1 {
            assert!(
                h.root
                    .world_change_snapshot(world, epoch - 1)
                    .await
                    .is_err()
            );
        }
        (changes, epoch + 1)
    };
    let map = gate_map(changes, world, channel)?;
    assert_eq!(map.base().layer_epoch(), Some(epoch));

    if !recovering {
        reset_fixture::admit(&h, assignment).await?;
    }
    let mut deps = Dependencies::new()?;
    deps.room = room.clone();
    let cells = map.movement_cells(room.movement_cells()).map_err(debug)?;
    let frame = map.frame_binding_digest(world);
    deps.combat_room = Some(
        room.bundle_view(
            cells.clone(),
            frame,
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: 100,
                y: 100,
                floor: 7,
            },
        )
        .ok_or("bundle movement room")?,
    );
    if recovering {
        sqlx::query(
            "INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)",
        )
        .bind(world.as_bytes().as_slice())
        .bind(channel.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;
        assert!(
            h.root
                .record_content_activation(
                    &crate::durability::content_activation::ContentActivationRequest {
                        world_id: world,
                        channel_id: channel,
                        activation_sequence: assignment,
                        previous_sequence: None,
                        server_artifact_digest: generation.identity().server_artifact_digest(),
                        client_artifact_digest: generation.identity().client_artifact_digest(),
                        frame_binding_digest: frame,
                    },
                )
                .await?
        );
    }
    let content_pin = ChannelContentPin::from_activation(
        world,
        assignment,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        (100, 100, 7),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        assignment,
        assignment,
        &format!("runtime-scope-assignment:{assignment}"),
        2,
        content_pin,
    )
    .map_err(debug)?;
    let mut admitted = deps.admitted;
    let reservation = runtime
        .reserve_fresh_session(admitted.game_session_id)
        .map_err(debug)?;
    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    admitted.runtime_actor = Some(actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(
        FreshAdmissionStore::from_root(h.root.clone())
            .current_session(admitted.game_session_id)
            .await?,
    );
    let item_fence = admitted.item_fence.ok_or("admitted item fence")?;
    // A positioned wire actor must already have the equipment state normally
    // initialized during first entry. Movement reads it through the live fence.
    let fresh = fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &item_fence,
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(|error| format!("gate actor admission equipment: {error:?}"))?;
    runtime
        .bind_attacker_lease(
            actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(item_fence.character_id.as_bytes())
                    .map_err(debug)?,
                item_fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    runtime
        .initialize_first_entry_position(actor)
        .map_err(debug)?;
    deps.actor = actor;
    deps.runtime = Mutex::new(runtime);

    let recovery = if matches!(intent, GateIntent::LoseReply) {
        Some(RecoverySource::start(&h).await?)
    } else {
        None
    };
    let premium = if matches!(intent, GateIntent::FuryEligibility(_)) {
        Some(crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::expiring_travel(id(40), &h.root).await?)
    } else {
        None
    };
    let mut owner = deps.owner(&h, &authority);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.reset_epoch = epoch;
    if let (GateIntent::FuryEligibility(eligibility), Some((premium, expire))) = (&intent, &premium)
    {
        owner.premium_coordinator = Some(premium);
        let session = admitted.game_session_id;
        owner.admit_premium(id(40), session);
        super::atelier_fixtures::fixture::eligible_at_level(&h.pool, i64::from(eligibility.level))
            .await?;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "Fury eligibility fence")?
            .ok_or("Fury eligibility fence")?;
        if eligibility.promoted {
            let purchase = super::atelier_fixtures::fixture::prepare(&h).await?;
            let promoted = owner
                .revision_sequencer
                .acquire(fence.character_id)
                .await
                .commit_npc_purchase(&h.root, &authority, &h.node, fence, purchase, premium)
                .await
                .map_err(debug)?;
            assert!(matches!(
                promoted,
                crate::durability::npc_purchase::PurchaseOutcome::Committed(_)
            ));
        }
        super::tutorial_vitals_fixture::native_asset_revisions(&h, generation).await?;
        let crate::gameplay_transport::CastFactsLoad::Ready { facts, .. } =
            crate::gameplay_transport::load_character_cast_facts(
                &h.root,
                &authority,
                fence.character_id,
            )
            .await
        else {
            return Err("Fury actor SQL cast facts".into());
        };
        assert_eq!(facts.level, eligibility.level);
        {
            let runtime = deps.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            assert!(
                states
                    .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
                    .is_some()
            );
        }
        if !eligibility.premium {
            expire();
        }
        assert_eq!(
            owner
                .refresh_and_apply_spell_access(actor, session)
                .await
                .premium_gate()
                .premium_current(),
            eligibility.premium,
        );
        assert_eq!(
            h.root
                .read_promotion_for_session(&authority, &h.node, fence.item_fence())
                .await?,
            eligibility.promoted,
        );
    } else {
        deps.initialize(&owner).await;
    }
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[6, 11, 53])
            .ok_or("movement and event capabilities")?;
    if !recovering {
        let announcement = wire(
            &owner,
            &mut admitted,
            1,
            COMMAND_TYPE_WORLD_EVENT_QUERY,
            Vec::new(),
        )
        .await?;
        let state = decode_world_event_state(&announcement).map_err(debug)?;
        assert_eq!(state.reset_epoch, epoch);
        assert_eq!(state.announcement.contains("Fury Gates"), fury_active);
        let saved: Vec<u8> = sqlx::query_scalar(
            "SELECT result FROM game_world_event_query_receipts WHERE command_id=1",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(saved, announcement);
    }
    match intent {
        GateIntent::Steps(steps) => {
            assert_gate_steps(&owner, &mut admitted, actor, epoch, steps).await?;
        }
        GateIntent::FuryEligibility(eligibility) => {
            assert_gate_steps(
                &owner,
                &mut admitted,
                actor,
                epoch,
                &[(StepDirection::West, eligibility.destination)],
            )
            .await?;
        }
        GateIntent::LoseReply => lose_gate_reply(&h, &owner, admitted, actor).await?,
        GateIntent::RetireAtPreflight => {
            retire_during_gate_step(&h, &authority, room, &owner, admitted, actor, epoch).await?;
        }
    }

    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}

async fn assert_gate_steps(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    actor: ExactActorRef,
    epoch: u64,
    steps: &[(StepDirection, MovementLocalPosition)],
) -> TestResult {
    for (index, &(direction, expected)) in steps.iter().enumerate() {
        let id = u64::try_from(index)? + 2;
        let payload = encode_step_intent(direction);
        let step = wire(
            owner,
            admitted,
            id,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            payload.clone(),
        )
        .await?;
        assert_eq!(
            decode_step_result(&step).map_err(debug)?,
            StepDisposition::Moved
        );
        assert_eq!(step, encode_step_result(StepDisposition::Moved));
        let arrival = owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?;
        assert_eq!(arrival.position(), expected, "epoch {epoch}, {direction:?}");
        let replay = wire(
            owner,
            admitted,
            id,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            payload,
        )
        .await?;
        assert_eq!(replay, step);
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?,
            arrival
        );
    }

    Ok(())
}

#[derive(Default)]
struct TestEpochFence(u64);

impl EpochFence for TestEpochFence {
    fn read(&mut self) -> Result<u64, FenceUnusable> {
        Ok(self.0)
    }

    fn persist(&mut self, epoch: u64) -> Result<(), FenceUnusable> {
        self.0 = epoch;
        Ok(())
    }
}

async fn lose_gate_reply(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    actor: ExactActorRef,
) -> TestResult {
    let earliest = admitted.continuity.server_sequence;
    let generation = admitted.continuity.connection_generation;
    let id = admitted.continuity.next_command_id;
    let expected = position(33215, 32273, 7);
    let command = |generation, command_id| {
        encode_client_command(
            generation,
            &ClientCommandValue {
                command_id,
                command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                payload: &encode_step_intent(StepDirection::East),
            },
        )
        .map_err(debug)
    };
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    write_frame(&mut client, &command(generation, id)?).await?;
    let disconnect_without_reading = async move {
        let arrival = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let arrived = owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(actor)
                    .map_err(debug)?;
                if arrived.position() == expected {
                    return Ok::<_, Box<dyn std::error::Error>>(arrived);
                }
                tokio::task::yield_now().await;
            }
        })
        .await??;
        // The command was committed while the client had read no response bytes.
        drop(client);
        Ok::<_, Box<dyn std::error::Error>>(arrival)
    };
    let serve = async { Ok(boxed_quest_connection(&mut server, admitted, owner).await) };
    let (arrival, end) = tokio::try_join!(disconnect_without_reading, serve)?;
    let old = match end {
        ConnectionEnd::AdmittedThenDisconnected(current)
        | ConnectionEnd::AdmittedThenClosed(current, _) => current,
        end => return Err(format!("expected the old transport to end, got {end:?}").into()),
    };
    assert_eq!(old.continuity.next_command_id, id + 1);
    assert_eq!(
        owner.lose_control(old, Duration::ZERO, None).await,
        ControlLossResult::Recorded,
    );
    let token = RecoverySource::token(42)?;
    let mut resumed = owner
        .resume(ResumeAttempt {
            game_session_id: old.game_session_id,
            recovery_material: token.as_bytes(),
            transport: AuthenticatedTransportRefV1::decode(&[42; 16]).map_err(debug)?,
            last_applied_server_sequence: earliest,
            supported_capabilities: &[6, 11, 53],
        })
        .await
        .map_err(debug)?;
    assert_eq!(resumed.continuity.connection_generation, generation + 1);
    assert_eq!(resumed.runtime_actor, Some(actor));
    let stored = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(resumed.game_session_id)
        .await?;
    assert_eq!(stored.current_connection_generation().get(), generation + 1);
    let observed = owner.observe(actor).await.ok_or("resumed gate position")?;
    assert_eq!(
        (
            observed.actor_position.x,
            observed.actor_position.y,
            observed.actor_position.floor
        ),
        (expected.x, expected.y, expected.floor),
    );
    let replay = wire(
        owner,
        &mut resumed,
        id,
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        encode_step_intent(StepDirection::East),
    )
    .await?;
    assert_eq!(replay, encode_step_result(StepDisposition::Moved));
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?,
        arrival
    );

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    write_frame(&mut client, &command(generation, id + 1)?).await?;
    let end = boxed_quest_connection(&mut server, resumed, owner).await;
    assert!(matches!(
        end,
        ConnectionEnd::AdmittedThenClosed(_, FoundationProtocolError::StaleConnectionGeneration),
    ));
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?,
        arrival
    );
    Ok(())
}

async fn retire_during_gate_step(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    room: &crate::content::QualifiedNativeEntryRoom,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    actor: ExactActorRef,
    epoch: u64,
) -> TestResult {
    use crate::gameplay_transport::paced_movement::STEP_PREFLIGHT_BARRIER;
    use std::sync::Arc;
    use tokio::sync::Notify;

    let before = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    let incumbent = admitted;
    let id = admitted.continuity.next_command_id;
    let barrier = Arc::new((Notify::new(), Notify::new()));
    let step = STEP_PREFLIGHT_BARRIER.scope(
        barrier.clone(),
        wire(
            owner,
            &mut admitted,
            id,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            encode_step_intent(StepDirection::East),
        ),
    );
    let retire = async {
        tokio::time::timeout(Duration::from_secs(3), barrier.0.notified()).await?;
        let world = incumbent.world_id;
        let published = sqlx::query_scalar::<_, bool>(
            "SELECT game_world_reset_publish(encode($1,'hex')::uuid,$2::text::numeric,
                    $3,$4,$3,$5,$6,'[]'::jsonb,1)",
        )
        .bind(world.as_bytes().as_slice())
        .bind(epoch.to_string())
        .bind(room.compiled().server_digest().as_slice())
        .bind(room.movement_cells().scope().map_revision.as_str())
        .bind(room.compiled().client_digest().as_slice())
        .bind(room.frame_binding().digest().as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert!(published);
        let reset = h
            .root
            .retiring_world_reset(world)
            .await?
            .ok_or("retiring gate epoch")?;
        assert_eq!(h.root.active_world_event_epoch(world).await?, Some(epoch));
        for _ in 0..2 {
            assert_eq!(
                h.root
                    .finish_world_reset(authority, &h.node, &reset, room, room)
                    .await
                    .map_err(debug)?,
                None,
            );
        }
        assert_eq!(
            owner
                .lose_control(incumbent, Duration::ZERO, Some(&reset))
                .await,
            ControlLossResult::Recorded,
        );
        let store = FreshAdmissionStore::from_root(h.root.clone());
        let session = store.current_session(incumbent.game_session_id).await?;
        let (loss, _) = store
            .owning_loss(
                incumbent.game_session_id,
                session
                    .current_control_loss_epoch()
                    .ok_or("reset loss epoch")?,
            )
            .await?
            .ok_or("durable planned reset loss")?;
        assert_eq!(loss.observation.cause, reset.loss_cause());
        assert_eq!(h.root.active_world_event_epoch(world).await?, Some(epoch));
        barrier.1.notify_one();
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (result, ()) = tokio::try_join!(step, retire)?;
    assert_eq!(result, encode_step_result(StepDisposition::Rejected));
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?,
        before
    );
    assert_eq!(
        h.root.active_world_event_epoch(incumbent.world_id).await?,
        Some(epoch)
    );

    // The old transport is no longer an admitted control path. Its replay
    // must disconnect at the serving fence without a snapshot or result.
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let replay = encode_client_command(
        incumbent.continuity.connection_generation,
        &ClientCommandValue {
            command_id: id,
            command_type: COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            payload: &encode_step_intent(StepDirection::East),
        },
    )
    .map_err(debug)?;
    write_frame(&mut client, &replay).await?;
    let end = boxed_quest_connection(&mut server, admitted, owner).await;
    let ConnectionEnd::AdmittedThenDisconnected(retired) = end else {
        return Err(format!("expected retired transport to disconnect, got {end:?}").into());
    };
    assert_eq!(retired.continuity.next_command_id, id + 1);
    drop(server);
    let mut reply = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut client, &mut reply).await?;
    assert!(reply.is_empty(), "retired transport sent {reply:?}");
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?,
        before
    );
    Ok(())
}
