use super::fixture::{Harness, debug};
use super::l6_paradox_native_fixtures::at;
use super::l6_world_pickups_fixtures::{
    ExpectedTeleport, NativeCrop, native_scene_with_appearances,
};
use super::quest_world_callbacks_fixtures::{callback, offering, wire};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use crate::content::native_gameplay::NativeGameplayState;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::overlay::TilePos;
use crate::map::view::{MapFacts, compose_tile, placement_key};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1, StepDirection, StepDisposition,
    decode_step_result_profile, encode_step_intent,
};

#[path = "classic_quest_native_fixtures/q6.rs"]
mod q6;

pub(super) const fn p(x: u16, y: u16, z: i8) -> Position {
    Position { x, y, floor: -z }
}

const fn tile(p: Position) -> TilePos {
    TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    }
}

const BLACK_KNIGHT_KEY: Position = p(32800, 31959, 7);
const BLACK_KNIGHT_LOCK: Position = p(32824, 31969, 8);
const BLACK_KNIGHT_GATE: Position = p(32874, 31974, 12);
const BLACK_KNIGHT_PORTAL: Position = p(32874, 31941, 12);
const BLACK_KNIGHT_REWARD_PORTAL: Position = p(32874, 31955, 11);
const CRUSADER_GATE: Position = p(32475, 31946, 13);
const CRUSADER_CHEST: Position = p(32427, 31943, 14);
const CRYSTAL_WAND_GATE: Position = p(32483, 31722, 15);
const CRYSTAL_WAND_PARCHMENT: Position = p(32478, 31611, 15);
const DEMONA_RINGS: [Position; 2] = [p(32504, 31596, 14), p(32515, 31596, 14)];
const DOUBLE_HERO_CHESTS: [Position; 2] = [p(33109, 31679, 13), p(33110, 31679, 13)];
const DOUBLET_BARREL: Position = p(32084, 32181, 8);
const DRUID_AMULET_DOOR: Position = p(32939, 31775, 9);
const DRUID_CHAIN: Position = p(32939, 31776, 9);
const EDRON_GOBLIN_CHESTS: [Position; 2] = [p(33095, 31800, 10), p(33095, 31801, 10)];
const ELEPHANT_TUSK_CHEST: Position = p(32922, 32755, 7);
const EXPLORER_BROOCH_BODY: Position = p(32636, 31873, 10);
const GRIFFIN_SHIELD_CHESTS: [Position; 3] = [
    p(32498, 31721, 15),
    p(32500, 31721, 15),
    p(32503, 31724, 15),
];
const HEAVEN_BLOSSOM_BARREL: Position = p(33104, 32154, 8);
const HEAVEN_BLOSSOM_START: Position = p(33058, 32157, 7);
const EXPLORER_BROOCH_START: Position = p(32636, 31874, 9);
const EXPLORER_BROOCH_GRATE: Position = p(32635, 31873, 9);
const HUNTER_HAT_DOOR: Position = p(32369, 32796, 10);
const HUNTER_CROSSBOW: Position = p(32369, 32795, 10);
const FANFARE_HOUSE_DOOR: Position = p(32375, 31810, 7);
const FANFARE_KEY: Position = p(32376, 31802, 7);
const FANFARE_CEMETERY_DOOR: Position = p(32408, 31785, 7);
const FANFARE_STAIRS: Position = p(32404, 31790, 7);
const FANFARE_LOCK: Position = p(32400, 31788, 8);
const FANFARE_HOLE: Position = p(32392, 31787, 8);
const FANFARE_CHEST: Position = p(32390, 31769, 9);
const MEDUSA_GATE: Position = p(33037, 32398, 11);
const MEDUSA_CHEST: Position = p(33049, 32399, 10);
const VAMPIRE_GATE: Position = p(33190, 31684, 14);
const SKJAAR: Position = p(32450, 32039, 8);
const NOBLE_ARMOR_GATE: Position = p(32448, 32042, 8);
const NOBLE_ARMOR_CRYPT: Position = p(32450, 32044, 8);
const PANPIPE_ENTRANCE: Position = p(32649, 32093, 7);
const PANPIPE_KEY: Position = p(32652, 32107, 7);
const PANPIPE_LOCK: Position = p(32643, 32128, 8);
const PANPIPE_CHEST: Position = p(32644, 32131, 8);
const WATERFALL_UPPER_POOL: Position = p(32968, 32626, 5);
const ORC_FORTRESS_GATE: Position = p(32981, 31760, 9);

fn start(route: &str) -> TestResult<Position> {
    if let Some(route) = super::q3_reward_fixtures::route(route) {
        return Ok(route.start);
    }
    Ok(match route {
        "mad-mage" => p(32397, 32138, 13),
        "mintwallin" => p(32575, 32216, 15),
        "minotaur-leather" => p(32303, 32413, 7),
        "nightmare-teddy" => p(33445, 32607, 11),
        "barbarian-test" => {
            super::qm48_mammoth_fixtures::horn_start(super::qm48_mammoth_fixtures::BARREL)
        }
        "black-knight-journey" => p(32800, 31960, 7),
        "crusader-helmet-journey" => p(32475, 31947, 13),
        "crystal-wand-journey" => p(32482, 31722, 15),
        "demona-ring-journey" | "griffin-shield-journey" => p(32482, 31722, 15),
        "double-hero-journey" => p(33115, 31674, 13),
        "doublet-journey" => p(32081, 32181, 7),
        "druid-outfits-journey" => p(32939, 31774, 9),
        "edron-goblin-journey" => p(33101, 31822, 9),
        "elephant-tusk-journey" => p(32922, 32756, 7),
        "explorer-brooch-journey" => EXPLORER_BROOCH_START,
        "heaven-blossom-journey" => HEAVEN_BLOSSOM_START,
        "hunter-outfits-journey" => p(32369, 32797, 10),
        "fanfare-journey" => p(FANFARE_HOUSE_DOOR.x, FANFARE_HOUSE_DOOR.y + 1, 7),
        "medusa-shield-journey" => p(32988, 32405, 12),
        "noble-armor-journey" => p(32449, 32039, 8),
        "orc-fortress-journey" => p(32981, 31761, 9),
        "panpipe-journey" => p(PANPIPE_ENTRANCE.x, PANPIPE_ENTRANCE.y - 1, 7),
        "vampire-shield-journey" => p(33163, 31638, 7),
        "waterfall-pool" => WATERFALL_UPPER_POOL,
        "portals" => p(32670, 31653, 10),
        "key-door-recovery" | "key-door-rollback" | "key-door-rollback-grace" => {
            p(32679, 31673, 10)
        }
        "keys" => p(32793, 31572, 7),
        "puzzle" => p(32804, 31587, 1),
        "devil" => p(32575, 32216, 15),
        "corpse" | "corpse-predecessor" | "corpse-shovel-rollback" | "corpse-scythe-rollback" => {
            p(32148, 32207, 7)
        }
        "bags" | "bags-reverse" => p(32804, 31584, 2),
        "tower" | "tower-reverse" => p(33073, 32170, 2),
        other => return q6::start(other).ok_or_else(|| "classic quest route".into()),
    })
}

pub(super) fn run(route: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    // The stateless STEP portal path runs deeper than the 64 MiB default.
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        route,
        256 << 20,
        move || {
            super::quest_world_callbacks_fixtures::scenario(
                &format!("classic-native-{route}"),
                start(route)?,
                false,
            )
        },
    )?;
    println!(
        "POSTGRES_CASE_COMPLETED classic-native-{route} duration={:?}",
        started.elapsed()
    );
    Ok(())
}

const PORTALS: [(Position, StepDirection, Position); 4] = [
    (
        p(32670, 31653, 10),
        StepDirection::West,
        p(32679, 31673, 10),
    ),
    (
        p(32676, 31646, 10),
        StepDirection::West,
        p(32725, 31589, 12),
    ),
    (p(32795, 31576, 5), StepDirection::West, p(32812, 31577, 5)),
    (p(32812, 31577, 5), StepDirection::North, p(32794, 31577, 5)),
];

const KEY_SOURCES: [(Position, u16, u8); 8] = [
    (p(32794, 31572, 7), 3001, 2),
    (p(32802, 31576, 7), 3002, 1),
    (p(32790, 31593, 7), 3003, 1),
    (p(32807, 31576, 6), 3004, 1),
    (p(32792, 31590, 6), 3005, 1),
    (p(32801, 31579, 6), 3006, 1),
    (p(32813, 31576, 5), 3007, 1),
    (p(32800, 31582, 2), 3008, 1),
];

const KEY_DOORS: [Position; 8] = [
    p(32814, 31597, 7),
    p(32796, 31597, 7),
    p(32811, 31597, 7),
    p(32809, 31593, 6),
    p(32794, 31582, 6),
    p(32814, 31595, 6),
    p(32797, 31592, 4),
    p(32804, 31585, 1),
];

fn crop(z: u8, bounds: (u16, u16, u16, u16), start: Position) -> TestResult<NativeCrop> {
    macro_rules! region {
        ($z:literal, $x:literal, $y:literal) => {
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z",
                $z,
                "-x",
                $x,
                "-y",
                $y,
                ".b3"
            ))
        };
    }
    let rx = bounds.0 / 256;
    let ry = bounds.1 / 256;
    let bytes: &'static [u8] = match (z, rx, ry) {
        (1, 128, 123) => region!("01", "128", "123"),
        (2, 128, 123) => region!("02", "128", "123"),
        (2, 129, 125) => region!("02", "129", "125"),
        (4, 128, 123) => region!("04", "128", "123"),
        (5, 128, 123) => region!("05", "128", "123"),
        (6, 127, 123) => region!("06", "127", "123"),
        (6, 128, 123) => region!("06", "128", "123"),
        (7, 126, 126) => region!("07", "126", "126"),
        (11, 130, 127) => region!("11", "130", "127"),
        (7, 125, 125) => region!("07", "125", "125"),
        (7, 128, 123) => region!("07", "128", "123"),
        (8, 125, 125) => region!("08", "125", "125"),
        (9, 125, 125) => region!("09", "125", "125"),
        (9, 128, 123) => region!("09", "128", "123"),
        (10, 127, 123) => region!("10", "127", "123"),
        (12, 127, 123) => region!("12", "127", "123"),
        (13, 126, 125) => region!("13", "126", "125"),
        (14, 126, 125) => region!("14", "126", "125"),
        (14, 127, 125) => region!("14", "127", "125"),
        (15, 126, 125) => region!("15", "126", "125"),
        (15, 127, 125) => region!("15", "127", "125"),
        _ => return Err("classic quest crop region".into()),
    };
    Ok(NativeCrop {
        bytes,
        region: (z, rx, ry),
        bounds,
        start: (start.x, start.y),
        expected: vec![],
    })
}

pub(super) fn world(
    native: &NativeGameplayState,
    route: &str,
    start: Position,
) -> TestResult<crate::map::boot::BundleWorld> {
    if let Some(sites) = q6::sites(route) {
        return super::qc_pinned_world::world_near(native, sites);
    }
    if let Some(route) = super::q3_reward_fixtures::route(route) {
        return super::qc_pinned_world::world_near(native, &[(route.chest.x, route.chest.y)]);
    }
    if let Some(route) = route.strip_prefix("q7-") {
        return super::q7_journey_fixtures::world(native, route);
    }
    if route == "barbarian-test" {
        return super::qm48_mammoth_fixtures::journey_world(native, start);
    }
    let sites: &[(u16, u16)] = match route {
        "black-knight-journey" => &[
            (BLACK_KNIGHT_KEY.x, BLACK_KNIGHT_KEY.y),
            (BLACK_KNIGHT_LOCK.x, BLACK_KNIGHT_LOCK.y),
            (BLACK_KNIGHT_GATE.x, BLACK_KNIGHT_GATE.y),
            (BLACK_KNIGHT_PORTAL.x, BLACK_KNIGHT_PORTAL.y),
        ],
        "crusader-helmet-journey" => &[
            (CRUSADER_GATE.x, CRUSADER_GATE.y),
            (CRUSADER_CHEST.x, CRUSADER_CHEST.y),
        ],
        "crystal-wand-journey" => &[
            (CRYSTAL_WAND_GATE.x, CRYSTAL_WAND_GATE.y),
            (32483, 31666),
            (CRYSTAL_WAND_PARCHMENT.x, CRYSTAL_WAND_PARCHMENT.y),
        ],
        "demona-ring-journey" => &[
            (CRYSTAL_WAND_GATE.x, CRYSTAL_WAND_GATE.y),
            (32483, 31666),
            (32504, 31577),
            (DEMONA_RINGS[1].x, DEMONA_RINGS[1].y),
        ],
        "double-hero-journey" => &[(DOUBLE_HERO_CHESTS[0].x, DOUBLE_HERO_CHESTS[0].y)],
        "doublet-journey" => &[(DOUBLET_BARREL.x, DOUBLET_BARREL.y)],
        "druid-outfits-journey" => &[(DRUID_CHAIN.x, DRUID_CHAIN.y)],
        "edron-goblin-journey" => &[
            (33101, 31822),
            (EDRON_GOBLIN_CHESTS[0].x, EDRON_GOBLIN_CHESTS[0].y),
        ],
        "elephant-tusk-journey" => &[(ELEPHANT_TUSK_CHEST.x, ELEPHANT_TUSK_CHEST.y)],
        "explorer-brooch-journey" => &[
            (EXPLORER_BROOCH_START.x, EXPLORER_BROOCH_START.y),
            (EXPLORER_BROOCH_BODY.x, EXPLORER_BROOCH_BODY.y),
        ],
        "griffin-shield-journey" => &[
            (CRYSTAL_WAND_GATE.x, CRYSTAL_WAND_GATE.y),
            (GRIFFIN_SHIELD_CHESTS[2].x, GRIFFIN_SHIELD_CHESTS[2].y),
        ],
        "heaven-blossom-journey" => &[
            (HEAVEN_BLOSSOM_START.x, HEAVEN_BLOSSOM_START.y),
            (HEAVEN_BLOSSOM_BARREL.x, HEAVEN_BLOSSOM_BARREL.y),
        ],
        "hunter-outfits-journey" => &[(HUNTER_CROSSBOW.x, HUNTER_CROSSBOW.y)],
        "fanfare-journey" => &[
            (FANFARE_KEY.x, FANFARE_KEY.y),
            (FANFARE_STAIRS.x, FANFARE_STAIRS.y),
            (FANFARE_CHEST.x, FANFARE_CHEST.y),
        ],
        "medusa-shield-journey" => &[
            (32987, 32405),
            (MEDUSA_GATE.x, MEDUSA_GATE.y),
            (33058, 32412),
        ],
        "noble-armor-journey" => &[(SKJAAR.x, SKJAAR.y)],
        "orc-fortress-journey" => &[(ORC_FORTRESS_GATE.x, ORC_FORTRESS_GATE.y)],
        "panpipe-journey" => &[
            (PANPIPE_ENTRANCE.x, PANPIPE_ENTRANCE.y),
            (PANPIPE_KEY.x, PANPIPE_KEY.y),
            (32644, 32121),
            (32616, 32095),
            (32624, 32112),
            (PANPIPE_CHEST.x, PANPIPE_CHEST.y),
        ],
        "vampire-shield-journey" => &[
            (start.x, start.y),
            (33136, 31593),
            (33169, 31588),
            (33144, 31589),
            (33114, 31674),
            (VAMPIRE_GATE.x, VAMPIRE_GATE.y),
        ],
        "waterfall-pool" => &[(WATERFALL_UPPER_POOL.x, WATERFALL_UPPER_POOL.y)],
        _ => &[],
    };
    if !sites.is_empty() {
        return super::qc_pinned_world::world_near(native, sites);
    }
    let crop = |z, bounds| crop(z, bounds, start);
    let mut teleports = Vec::new();
    let mut extras: &[u16] = &[];
    let specs = match route {
        "mad-mage" => vec![
            crop(13, (32396, 32138, 32398, 32139))?,
            crop(15, (32576, 32194, 32581, 32200))?,
            crop(14, (32567, 32195, 32580, 32200))?,
        ],
        "mintwallin" => {
            extras = &[2773, 1270];
            vec![
                crop(15, (32574, 32215, 32578, 32218))?,
                crop(14, (32590, 32097, 32602, 32108))?,
            ]
        }
        "minotaur-leather" => vec![crop(7, (32301, 32413, 32305, 32417))?],
        "nightmare-teddy" => vec![crop(11, (33444, 32605, 33447, 32609))?],
        "portals" => {
            for ((x, y, z), (dx, dy, dz)) in [
                ((32669, 31653, 10), (32679, 31673, 10)),
                ((32675, 31646, 10), (32725, 31589, 12)),
                ((32794, 31576, 5), (32812, 31577, 5)),
                ((32812, 31576, 5), (32794, 31577, 5)),
            ] {
                teleports.push(ExpectedTeleport {
                    position: (x, y, z),
                    ordinal: 1,
                    destination: (dx, dy, dz),
                });
            }
            vec![
                crop(10, (32669, 31653, 32672, 31655))?,
                crop(10, (32675, 31646, 32677, 31647))?,
                crop(10, (32679, 31673, 32680, 31674))?,
                crop(12, (32725, 31589, 32726, 31590))?,
                crop(5, (32794, 31576, 32796, 31578))?,
                crop(5, (32812, 31576, 32814, 31578))?,
            ]
        }
        "key-door-recovery" | "key-door-rollback" | "key-door-rollback-grace" => {
            vec![crop(10, (32674, 31669, 32681, 31675))?]
        }
        "keys" => {
            extras = &[2773, 1282, 1772];
            let around = |point: Position| {
                crop(
                    point.floor.unsigned_abs(),
                    (point.x - 1, point.y - 1, point.x + 2, point.y + 2),
                )
            };
            // Key 3007 is beside the eastern portal.
            teleports.push(ExpectedTeleport {
                position: (32812, 31576, 5),
                ordinal: 1,
                destination: (32794, 31577, 5),
            });
            let mut specs: Vec<_> = KEY_SOURCES
                .iter()
                .filter(|(point, _, _)| point.floor != -7)
                .map(|(point, _, _)| around(*point))
                .collect::<Result<_, _>>()?;
            specs.insert(0, crop(7, (32789, 31571, 32816, 31599))?);
            specs.extend(
                KEY_DOORS
                    .into_iter()
                    .filter(|point| point.floor != -7)
                    .map(around)
                    .collect::<Result<Vec<_>, _>>()?,
            );
            specs
        }
        "puzzle" => {
            extras = &[2773, 1282, 1772];
            vec![
                crop(1, (32801, 31582, 32807, 31588))?,
                crop(2, (32800, 31581, 32806, 31585))?,
                crop(7, (32789, 31578, 32794, 31597))?,
                crop(9, (32815, 31598, 32820, 31602))?,
                crop(6, (32701, 31639, 32702, 31640))?,
            ]
        }
        "devil" => {
            extras = &[435];
            vec![
                crop(15, (32574, 32215, 32578, 32218))?,
                crop(14, (32587, 32098, 32594, 32104))?,
                crop(14, (32467, 32117, 32470, 32120))?,
                crop(14, (32450, 32141, 32483, 32177))?,
                crop(15, (32454, 32142, 32485, 32178))?,
            ]
        }
        "corpse" | "corpse-predecessor" | "corpse-shovel-rollback" | "corpse-scythe-rollback" => {
            extras = &[594, 3651, 3652, 3605];
            vec![
                crop(7, (32146, 32207, 32149, 32208))?,
                crop(8, (32142, 32205, 32171, 32222))?,
                crop(9, (32163, 32204, 32192, 32227))?,
            ]
        }
        "bags" | "bags-reverse" => vec![crop(2, (32800, 31582, 32806, 31585))?],
        "tower" | "tower-reverse" => vec![crop(2, (33071, 32169, 33080, 32172))?],
        _ => return Err("classic quest crop".into()),
    };
    native_scene_with_appearances(native, specs, &teleports, extras)
}

async fn relocate(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    at: Position,
) -> TestResult {
    super::l6_native_signs_fixtures::relocate(
        owner,
        admitted.runtime_actor.ok_or("actor")?,
        admitted.game_session_id,
        at,
    )
    .await
    .map_err(|error| format!("classic quest fixture landing at {at:?}: {error}").into())
}

async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
) -> TestResult {
    expect_step(owner, admitted, direction, StepDisposition::Moved).await
}

pub(super) async fn expect_step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
    expected: StepDisposition,
) -> TestResult {
    owner.clock_origin -= std::time::Duration::from_secs(2);
    let before = at(owner, admitted).await?;
    let reply = wire(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        1,
        encode_step_intent(direction),
    )
    .await?;
    assert_eq!(
        decode_step_result_profile(&reply, true, true)
            .map_err(debug)?
            .disposition,
        expected,
        "STEP {direction:?} from {before:?}"
    );
    Ok(())
}

fn target(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    position: Position,
    ordinal: u8,
) -> TestResult<WorldObjectTarget> {
    let map = owner.bundle_map().ok_or("classic quest map")?;
    let key = placement_key(tile(position), ordinal).ok_or("placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

pub(super) async fn use_object(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    position: Position,
    ordinal: u8,
) -> TestResult<UseDisposition> {
    owner.clock_origin -= std::time::Duration::from_millis(500);
    let payload =
        oteryn_protocol_oteryn::world_object::encode_use_intent(&target(owner, position, ordinal)?)
            .map_err(debug)?;
    let reply = wire(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        2,
        payload,
    )
    .await?;
    decode_use_result(&reply).map_err(debug)
}

pub(super) async fn use_tool(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    tool: u16,
    position: Position,
    ordinal: u8,
    offset: usize,
) -> TestResult<UseDisposition> {
    owner.clock_origin -= std::time::Duration::from_millis(500);
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(target(owner, position, ordinal)?)),
        use_with_position: None,
    })
    .map_err(debug)?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native items")?;
    let reference = native
        .item_index()
        .ok_or("item index")?
        .definition_ref(
            "Item",
            &format!("oteryn:item.tibia.i{tool}"),
            "definition-r1",
        )
        .ok_or("tool definition")?;
    let (next, disposition, _) = super::item_craft_fixtures::exchange_selected(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(reference),
        offset,
    )
    .await?;
    *admitted = next;
    Ok(disposition)
}

async fn approach(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    object: Position,
) -> TestResult {
    for (dx, dy) in [
        (1, 0),
        (0, 1),
        (-1, 0),
        (0, -1),
        (1, 1),
        (1, -1),
        (-1, 1),
        (-1, -1),
        (0, 0),
    ] {
        let next = Position {
            x: u16::try_from(i32::from(object.x) + dx)?,
            y: u16::try_from(i32::from(object.y) + dy)?,
            ..object
        };
        if walkable(owner, next) {
            return relocate(owner, admitted, next).await;
        }
    }
    Err(format!("no usable approach to {object:?}").into())
}

fn has(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    position: Position,
    appearance: u16,
) -> TestResult<bool> {
    let map = owner.bundle_map().ok_or("scene map")?;
    Ok(compose_tile(&map.overlay, &map.facts, tile(position))
        .map_err(debug)?
        .ok_or("scene tile")?
        .entries
        .iter()
        .any(|entry| entry.facts.appearance_id == appearance))
}

async fn keyed_door(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    position: Position,
    number: u16,
) -> TestResult {
    approach(owner, admitted, position).await?;
    use_carried_key(owner, admitted, h, position, number).await
}

pub(super) async fn use_carried_key(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    position: Position,
    number: u16,
) -> TestResult {
    use crate::gameplay_transport::{connection::UseCommand, item_view::ItemKey};
    let bytes: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(k.item_instance_id) FROM game_item_keys k
         JOIN game_item_container_entries e USING (item_instance_id) WHERE k.key_number=$1",
    )
    .bind(i32::from(number))
    .fetch_one(&h.pool)
    .await?;
    owner.clock_origin -= crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN;
    let outcome = owner
        .use_bundle_key(
            admitted.runtime_actor.ok_or("actor")?,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: placement_key(tile(position), 1).ok_or("keyed door")?,
                item_fence: admitted.item_fence,
            },
            ItemKey::Instance(bytes.try_into().map_err(|_| "carried key identity")?),
            &target(owner, position, 1)?,
        )
        .await
        .ok_or("numbered door use")?;
    assert_eq!(
        outcome.disposition,
        UseDisposition::Committed,
        "source door {position:?} number {number}"
    );
    assert!(walkable(owner, position), "opened source door {position:?}");
    Ok(())
}

async fn loose_key(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    position: Position,
    ordinal: u8,
    number: u16,
) -> TestResult {
    use crate::gameplay_transport::{
        connection::UseCommand,
        item_move::{LoopMove, LoopMoveResult, LoopTarget},
        item_view::ItemKey,
    };
    approach(owner, admitted, position).await?;
    let map = owner.bundle_map().ok_or("loose key map")?;
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: 8_000 + u64::from(number),
        item_fence: admitted.item_fence,
    };
    let source = placement_key(tile(position), ordinal).ok_or("loose key")?;
    let visible = compose_tile(&map.overlay, &map.facts, tile(position))
        .map_err(debug)?
        .ok_or("loose key tile")?;
    assert!(
        visible.entries.iter().any(|entry| matches!(
            entry.source,
            crate::map::view::EntrySource::Base { placement_key, movable: true, .. }
                if placement_key == source
        )),
        "the map view must publish a handle for key {number}"
    );
    let intent = LoopMove {
        item: ItemKey::MapBase {
            bundle_digest: map.overlay.base().digest(),
            placement_key: source,
            reset_epoch: owner.reset_epoch,
        },
        count: None,
        target: LoopTarget::MainBackpack,
        slot: None,
    };
    assert_eq!(
        owner
            .move_loop_item(admitted.runtime_actor.ok_or("actor")?, command, intent)
            .await,
        LoopMoveResult::Committed,
        "loose source key {number}"
    );
    Ok(())
}

async fn completed(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    quest: &str,
) -> TestResult<bool> {
    let fence = admitted.item_fence.ok_or("claim fence")?;
    let snapshot = owner
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    Ok(snapshot
        .states()
        .get(quest)
        .is_some_and(|state| state.completed))
}

pub(super) async fn reward(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    position: Position,
    ordinal: u8,
) -> TestResult {
    assert_eq!(
        use_object(owner, admitted, position, ordinal).await?,
        UseDisposition::Committed,
        "native claim at {position:?}"
    );
    assert_eq!(
        use_object(owner, admitted, position, ordinal).await?,
        UseDisposition::NothingToUse,
        "native claim at {position:?} is once per character"
    );
    Ok(())
}

async fn reward_pair(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    tower: bool,
    reverse: bool,
) -> TestResult {
    let (quest, positions, root, children): (_, _, _, [&[(u16, i64)]; 2]) = if tower {
        (
            "oteryn:quest.dragon_tower_quest",
            [p(33072, 32169, 2), p(33078, 32169, 2)],
            2854,
            [
                &[(266, 1), (268, 1), (3448, 60), (3449, 30)],
                &[(3029, 2), (3350, 1)],
            ],
        )
    } else {
        (
            "oteryn:quest.draconia_quest",
            [p(32803, 31582, 2), p(32804, 31582, 2)],
            2853,
            [&[(3284, 1), (3297, 1)], &[(3051, 1), (3081, 1)]],
        )
    };
    if !tower {
        // The level-25 door occupies the only approach inside this room.
        let gate = p(32804, 31583, 2);
        relocate(owner, admitted, p(32804, 31584, 2)).await?;
        super::questpc6_fibula_route_fixtures::level(owner, admitted, 25).await?;
        assert_eq!(
            use_object(owner, admitted, gate, 1).await?,
            UseDisposition::Committed
        );
        // Both chests stand beside the doorway, and neither lets a player stand on it.
        assert_eq!(at(owner, admitted).await?, gate);
    }
    for (index, selected) in if reverse { [1, 0] } else { [0, 1] }
        .into_iter()
        .enumerate()
    {
        let pos = positions[selected];
        if tower {
            use super::l6_paradox_native_fixtures::walk;
            walk(owner, admitted, p(pos.x, 32170, 2)).await?;
        }
        reward(owner, admitted, pos, 1).await?;
        assert_eq!(completed(owner, admitted, quest).await?, index == 1);
    }
    let roots: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity FROM game_reward_claim_mint_receipts r
         JOIN game_item_instances i USING (item_instance_id) LIMIT 3",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(roots, vec![(format!("oteryn:item.tibia.i{root}"), 1); 2]);
    let actual: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity FROM game_reward_claim_mint_receipts r
         JOIN game_item_nested_entries e ON e.parent_item_instance_id=r.item_instance_id
         JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id
         ORDER BY i.definition_production_key LIMIT 7",
    )
    .fetch_all(&h.pool)
    .await?;
    let mut expected = children
        .into_iter()
        .flatten()
        .map(|(i, count)| (format!("oteryn:item.tibia.i{i}"), *count))
        .collect::<Vec<_>>();
    expected.sort();
    assert_eq!(actual, expected);
    if !tower {
        use crate::content::ReferenceItemField::Known;
        let key = "oteryn:item.tibia.i3081";
        let profile = owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .and_then(|native| native.item_policy(key, "definition-r1"))
            .ok_or("stone skin amulet definition")?;
        assert!(
            matches!(&profile.record().semantics.charges, Known(charges) if charges.count == Known(5))
        );
        let override_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_item_timed_states t JOIN game_item_instances i USING (item_instance_id)
             WHERE i.definition_production_key=$1",
        ).bind(key).fetch_one(&h.pool).await?;
        assert_eq!(
            override_count, 0,
            "the Crystal reward uses the full five-charge default"
        );
    }
    Ok(())
}

async fn draconia_puzzle(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let landing = p(32701, 31639, 6);
    step(owner, admitted, StepDirection::East).await?;
    assert_eq!(at(owner, admitted).await?, p(32803, 31587, 1));
    let (cache, _, ordinal) = KEY_SOURCES[7];
    approach(owner, admitted, cache).await?;
    reward(owner, admitted, cache, ordinal).await?;
    keyed_door(owner, admitted, h, KEY_DOORS[7], 3008).await?;
    walk_to(owner, admitted, KEY_DOORS[7], 0).await?;
    for x in [32803, 32805] {
        let lever = p(x, 31584, 1);
        assert_eq!(
            use_object(owner, admitted, lever, 1).await?,
            UseDisposition::Committed
        );
        assert!(has(owner, lever, 2773)?);
    }
    walk_to(owner, admitted, p(32804, 31587, 1), 0).await?;
    step(owner, admitted, StepDirection::East).await?;
    assert_eq!(at(owner, admitted).await?, landing);
    for (lever, obstacle, appearance) in [
        (p(32792, 31595, 7), p(32792, 31581, 7), 1282),
        (p(32792, 31579, 7), p(32790, 31594, 7), 1772),
    ] {
        approach(owner, admitted, lever).await?;
        assert!(has(owner, obstacle, appearance)?);
        assert_eq!(
            use_object(owner, admitted, lever, 1).await?,
            UseDisposition::Committed
        );
        assert!(!has(owner, obstacle, appearance)?);
        assert_eq!(
            use_object(owner, admitted, lever, 1).await?,
            UseDisposition::Committed
        );
        assert!(has(owner, obstacle, appearance)?);
    }
    let escape = callback("draconia-escape-35012")?;
    let fence = admitted.item_fence.ok_or("escape fence")?;
    for paid in [false, true] {
        if paid {
            offering(owner, fence, &escape.offerings[0], 900).await?;
        }
        relocate(owner, admitted, p(32816, 31599, 9)).await?;
        step(owner, admitted, StepDirection::West).await?;
        assert_eq!(
            at(owner, admitted).await?,
            if paid { landing } else { p(32818, 31599, 9) }
        );
        let burned: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_quest_callback_consumptions")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(burned, i64::from(paid));
    }
    let gate = p(32804, 31583, 2);
    relocate(owner, admitted, p(32804, 31584, 2)).await?;
    for (level, expected) in [
        (24, UseDisposition::Locked),
        (25, UseDisposition::Committed),
    ] {
        super::questpc6_fibula_route_fixtures::level(owner, admitted, level).await?;
        assert_eq!(use_object(owner, admitted, gate, 1).await?, expected);
    }
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    route: &str,
) -> TestResult {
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
        .ok_or("classic quest capabilities")?;
    if let Some(route) = route.strip_prefix("q7-") {
        return super::q7_journey_fixtures::exercise(owner, admitted, h, route).await;
    }
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_DIAGONAL_MOVEMENT_V1)
    );
    if let Some(route) = super::q3_reward_fixtures::route(route) {
        return super::q3_reward_fixtures::exercise(owner, admitted, h, route).await;
    }
    match route {
        "mad-mage" | "mintwallin" | "minotaur-leather" | "nightmare-teddy" => {
            q4_access(owner, admitted, h, route).await?;
        }
        "barbarian-test" => super::qm48_mammoth_fixtures::journey(owner, admitted, h).await?,
        "black-knight-journey" => black_knight(owner, admitted, h).await?,
        "crusader-helmet-journey" => crusader_helmet(owner, admitted, h).await?,
        "crystal-wand-journey" => crystal_wand(owner, admitted, h).await?,
        "demona-ring-journey" => demona_ring(owner, admitted, h).await?,
        "double-hero-journey" => double_hero(owner, admitted, h).await?,
        "doublet-journey" => doublet(owner, admitted, h).await?,
        "druid-outfits-journey" => druid_outfits(owner, admitted, h).await?,
        "edron-goblin-journey" => edron_goblin(owner, admitted, h).await?,
        "elephant-tusk-journey" => elephant_tusk(owner, admitted, h).await?,
        "explorer-brooch-journey" => explorer_brooch(owner, admitted, h).await?,
        "griffin-shield-journey" => griffin_shield(owner, admitted, h).await?,
        "heaven-blossom-journey" => heaven_blossom(owner, admitted, h).await?,
        "hunter-outfits-journey" => hunter_outfits(owner, admitted, h).await?,
        "fanfare-journey" => fanfare(owner, admitted, h).await?,
        "medusa-shield-journey" => medusa_shield(owner, admitted, h).await?,
        "noble-armor-journey" => noble_armor(owner, admitted, h).await?,
        "orc-fortress-journey" => orc_fortress(owner, admitted, h).await?,
        "panpipe-journey" => panpipe(owner, admitted, h).await?,
        "vampire-shield-journey" => vampire_shield(owner, admitted, h).await?,
        "waterfall-pool" => waterfall_pool(owner, admitted, h).await?,
        "portals" => {
            for (from, direction, destination) in PORTALS {
                relocate(owner, admitted, from).await?;
                step(owner, admitted, direction).await?;
                assert_eq!(at(owner, admitted).await?, destination);
            }
        }
        "key-door-recovery" => {
            key_door_recovery(owner, *admitted, h, KeyDoorFault::CommitAcknowledgement).await?
        }
        "key-door-rollback" => {
            key_door_recovery(owner, *admitted, h, KeyDoorFault::Rollback).await?
        }
        "key-door-rollback-grace" => {
            key_door_recovery(owner, *admitted, h, KeyDoorFault::RollbackAtGrace).await?
        }
        "keys" => {
            for ((position, number, ordinal), door) in KEY_SOURCES.into_iter().zip(KEY_DOORS) {
                if number == 3003 {
                    for lever in [p(32792, 31595, 7), p(32792, 31579, 7)] {
                        approach(owner, admitted, lever).await?;
                        assert_eq!(
                            use_object(owner, admitted, lever, 1).await?,
                            UseDisposition::Committed
                        );
                    }
                }
                if matches!(number, 3002 | 3008) {
                    approach(owner, admitted, position).await?;
                    reward(owner, admitted, position, ordinal).await?;
                } else {
                    loose_key(owner, admitted, position, ordinal, number).await?;
                }
                keyed_door(owner, admitted, h, door, number).await?;
            }
            let numbers: Vec<i32> = sqlx::query_scalar(
                "SELECT key_number FROM game_item_keys ORDER BY key_number LIMIT 9",
            )
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(numbers, (3001..=3008).collect::<Vec<_>>());
        }
        "puzzle" => draconia_puzzle(owner, admitted, h).await?,
        "devil" => devil(owner, admitted, h).await?,
        "corpse" | "corpse-predecessor" | "corpse-shovel-rollback" | "corpse-scythe-rollback" => {
            corpse(owner, admitted, h, route).await?
        }
        "bags" | "bags-reverse" | "tower" | "tower-reverse" => {
            reward_pair(
                owner,
                admitted,
                h,
                route.starts_with("tower"),
                route.ends_with("reverse"),
            )
            .await?;
        }
        other => q6::exercise(owner, admitted, h, other).await?,
    }
    Ok(())
}

async fn fanfare(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    const QUEST: &str = "oteryn:quest.fanfare_quest";
    expect_step(
        owner,
        admitted,
        StepDirection::North,
        StepDisposition::Blocked,
    )
    .await?;
    assert_eq!(
        use_object(owner, admitted, FANFARE_HOUSE_DOOR, 1).await?,
        UseDisposition::Committed
    );
    step(owner, admitted, StepDirection::North).await?;
    assert_eq!(at(owner, admitted).await?, FANFARE_HOUSE_DOOR);
    walk_to(owner, admitted, p(FANFARE_KEY.x, FANFARE_KEY.y + 1, 7), 0).await?;
    reward(owner, admitted, FANFARE_KEY, 1).await?;
    assert!(!completed(owner, admitted, QUEST).await?);

    walk_to(
        owner,
        admitted,
        p(FANFARE_CEMETERY_DOOR.x, FANFARE_CEMETERY_DOOR.y - 1, 7),
        0,
    )
    .await?;
    expect_step(
        owner,
        admitted,
        StepDirection::South,
        StepDisposition::Blocked,
    )
    .await?;
    assert_eq!(
        use_object(owner, admitted, FANFARE_CEMETERY_DOOR, 1).await?,
        UseDisposition::Committed
    );
    step(owner, admitted, StepDirection::South).await?;
    assert_eq!(at(owner, admitted).await?, FANFARE_CEMETERY_DOOR);
    walk_to(
        owner,
        admitted,
        p(FANFARE_STAIRS.x, FANFARE_STAIRS.y - 1, 7),
        0,
    )
    .await?;
    step(owner, admitted, StepDirection::South).await?;
    assert_eq!(
        at(owner, admitted).await?,
        p(FANFARE_STAIRS.x, FANFARE_STAIRS.y + 1, 8)
    );
    walk_to(owner, admitted, p(FANFARE_LOCK.x + 1, FANFARE_LOCK.y, 8), 0).await?;
    expect_step(
        owner,
        admitted,
        StepDirection::West,
        StepDisposition::Blocked,
    )
    .await?;
    use_carried_key(owner, admitted, h, FANFARE_LOCK, 3520).await?;
    step(owner, admitted, StepDirection::West).await?;
    assert_eq!(at(owner, admitted).await?, FANFARE_LOCK);

    walk_to(owner, admitted, p(FANFARE_HOLE.x + 1, FANFARE_HOLE.y, 8), 0).await?;
    step(owner, admitted, StepDirection::West).await?;
    assert_eq!(
        at(owner, admitted).await?,
        p(FANFARE_HOLE.x, FANFARE_HOLE.y, 9)
    );
    walk_to(owner, admitted, FANFARE_CHEST, 1).await?;
    assert!(!completed(owner, admitted, QUEST).await?);
    reward(owner, admitted, FANFARE_CHEST, 1).await?;
    assert!(completed(owner, admitted, QUEST).await?);
    assert_minted(h, &["oteryn:item.tibia.i2955"]).await
}

async fn panpipe(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    const QUEST: &str = "oteryn:quest.panpipe_quest";
    let fence = admitted.item_fence.ok_or("Panpipe tools item fence")?;
    for (ordinal, key) in ["oteryn:item.tibia.i3457", "oteryn:item.tibia.i3003"]
        .into_iter()
        .enumerate()
    {
        super::quest_world_callbacks_fixtures::input_item(
            owner,
            fence,
            &oteryn_gameplay_quests::quest::world_callbacks::Offering {
                position: start("panpipe-journey")?,
                item: key.into(),
                count: 1,
            },
            900 + u64::try_from(ordinal)?,
            true,
        )
        .await?;
    }

    walk_to(owner, admitted, PANPIPE_KEY, 1).await?;
    reward(owner, admitted, PANPIPE_KEY, 1).await?;
    assert!(!completed(owner, admitted, QUEST).await?);

    walk_to(owner, admitted, start("panpipe-journey")?, 0).await?;
    assert!(has(owner, PANPIPE_ENTRANCE, 606)?);
    step(owner, admitted, StepDirection::South).await?;
    assert_eq!(at(owner, admitted).await?, PANPIPE_ENTRANCE);
    step(owner, admitted, StepDirection::North).await?;
    assert_eq!(
        use_tool(owner, admitted, 3457, PANPIPE_ENTRANCE, 0, 0).await?,
        UseDisposition::Committed,
    );
    assert!(has(owner, PANPIPE_ENTRANCE, 607)?);
    step(owner, admitted, StepDirection::South).await?;
    assert_eq!(
        at(owner, admitted).await?,
        p(PANPIPE_ENTRANCE.x, PANPIPE_ENTRANCE.y, 8)
    );

    let first_ladder = p(32644, 32121, 12);
    walk_to(owner, admitted, first_ladder, 1).await?;
    assert_eq!(
        use_object(owner, admitted, first_ladder, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(at(owner, admitted).await?.floor, -11);
    for spot in [p(32616, 32095, 11), p(32615, 32095, 10)] {
        walk_to(owner, admitted, spot, 1).await?;
        assert_eq!(
            use_tool(owner, admitted, 3003, spot, 0, 0).await?,
            UseDisposition::Committed
        );
        assert_eq!(at(owner, admitted).await?.floor, spot.floor + 1);
    }
    let last_ladder = p(32624, 32112, 9);
    walk_to(owner, admitted, last_ladder, 1).await?;
    assert_eq!(
        use_object(owner, admitted, last_ladder, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(at(owner, admitted).await?.floor, -8);

    walk_to(owner, admitted, p(PANPIPE_LOCK.x, PANPIPE_LOCK.y - 1, 8), 0).await?;
    assert_eq!(
        use_object(owner, admitted, PANPIPE_LOCK, 1).await?,
        UseDisposition::Locked
    );
    use_carried_key(owner, admitted, h, PANPIPE_LOCK, 4055).await?;
    step(owner, admitted, StepDirection::South).await?;
    assert_eq!(at(owner, admitted).await?, PANPIPE_LOCK);
    walk_to(owner, admitted, PANPIPE_CHEST, 1).await?;
    reward(owner, admitted, PANPIPE_CHEST, 1).await?;
    assert!(completed(owner, admitted, QUEST).await?);
    assert_minted(h, &["oteryn:item.tibia.i2853", "oteryn:item.tibia.i2969"]).await?;
    let contents: Vec<(String, i64)> = sqlx::query_as(
        "SELECT item.definition_production_key, item.quantity
           FROM game_reward_claim_mint_receipts receipt
           JOIN game_item_instances bag USING (item_instance_id)
           JOIN game_item_nested_entries entry ON entry.parent_item_instance_id = bag.item_instance_id
           JOIN game_item_instances item ON item.item_instance_id = entry.item_instance_id
          WHERE bag.definition_production_key = 'oteryn:item.tibia.i2853'
          ORDER BY item.definition_production_key",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        contents,
        [
            ("oteryn:item.tibia.i2953".to_owned(), 1),
            ("oteryn:item.tibia.i3033".to_owned(), 2),
            ("oteryn:item.tibia.i3050".to_owned(), 1),
        ],
    );
    Ok(())
}

async fn black_knight(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    const QUEST: &str = "oteryn:quest.black_knight_quest";
    const CREATURE: &str = "oteryn:creature.black_knight";
    super::questpc6_fibula_route_fixtures::level(owner, admitted, 50).await?;
    assert!(!completed(owner, admitted, QUEST).await?);
    reward(owner, admitted, BLACK_KNIGHT_KEY, 1).await?;
    let key_stage: i64 = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks
          WHERE quest_key=$1 AND track_key='oteryn:quest-progress/m01c-black-knight-route'",
    )
    .bind(QUEST)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        key_stage, 1,
        "the source key advances the authored collection stage"
    );
    assert!(!completed(owner, admitted, QUEST).await?);

    // Transfer between the surface, villa and expertise floor; each obstacle
    // and the subsequent teleport use their committed map placements.
    keyed_door(owner, admitted, h, BLACK_KNIGHT_LOCK, 5010).await?;
    walk_to(owner, admitted, BLACK_KNIGHT_LOCK, 0).await?;
    relocate(owner, admitted, p(32874, 31975, 12)).await?;
    assert_eq!(
        use_object(owner, admitted, BLACK_KNIGHT_GATE, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(at(owner, admitted).await?, BLACK_KNIGHT_GATE);
    walk_to(owner, admitted, p(32874, 31942, 12), 0).await?;
    step(owner, admitted, StepDirection::North).await?;
    assert_eq!(at(owner, admitted).await?, p(32874, 31948, 11));

    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    clear_guardian(owner, admitted, p(32874, 31946, 11), CREATURE, 610).await?;

    for (chest, finishes) in [(p(32868, 31955, 11), false), (p(32880, 31955, 11), true)] {
        walk_to(owner, admitted, chest, 1).await?;
        reward(owner, admitted, chest, 1).await?;
        assert_eq!(completed(owner, admitted, QUEST).await?, finishes);
    }
    assert_minted(h, &["oteryn:item.tibia.i3381", "oteryn:item.tibia.i3419"]).await?;
    walk_to(owner, admitted, p(32874, 31954, 11), 0).await?;
    step(owner, admitted, StepDirection::South).await?;
    assert_eq!(
        at(owner, admitted).await?,
        p(32874, 31942, 12),
        "return via {BLACK_KNIGHT_REWARD_PORTAL:?}"
    );
    Ok(())
}

async fn clear_guardian(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    spawn: Position,
    creature: &str,
    command: u64,
) -> TestResult {
    let guardian = {
        let mut runtime = owner.runtime.lock().await;
        let health = runtime
            .companion_policy(creature)
            .map_err(debug)?
            .maximum_health;
        let position = super::quest_world_callbacks_fixtures::local(spawn);
        let actor = runtime
            .admit_encounter_actor(creature, health, position)
            .map_err(debug)?;
        runtime
            .install_creature_policy(actor, creature)
            .map_err(debug)?;
        actor
    };
    super::questpc7_native_deaths_fixtures::lethal_creature(
        owner, admitted, guardian, command, creature,
    )
    .await?;
    owner
        .runtime
        .lock()
        .await
        .remove_encounter_actor(guardian)
        .map_err(debug)?;
    Ok(())
}

async fn crusader_helmet(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    cross_expertise_door(owner, admitted, CRUSADER_GATE, 1, 35).await?;
    // Crystal's east-west spider web is a separate Fire Bug interaction.
    // Seed its cleared passage so this journey exercises the gate, descent and cache.
    let web = p(32460, 31928, 14);
    let map = owner.bundle_map().ok_or("Crusader map")?;
    let key = crate::map::view::placement_key(tile(web), 1).ok_or("Crusader web key")?;
    let web_entry = compose_tile(&map.overlay, &map.facts, tile(web))
        .map_err(debug)?
        .ok_or("Crusader web tile")?
        .entries
        .into_iter()
        .find(|entry| {
            matches!(entry.source, crate::map::view::EntrySource::Base { placement_key, .. }
                if placement_key == key)
        })
        .ok_or("Crusader source web")?;
    assert_eq!(web_entry.facts.appearance_id, 183);
    assert!(!walkable(owner, web), "the source web blocks the passage");
    assert!(map.facts.apply_quest_callback(
        key,
        map.facts.object_revision(key),
        web_entry.facts,
        &[key],
        &[],
        false,
        None,
    ));
    assert!(
        walkable(owner, web),
        "the cleared source passage is walkable"
    );
    walk_to(owner, admitted, CRUSADER_CHEST, 1).await?;
    reward(owner, admitted, CRUSADER_CHEST, 1).await?;
    assert_minted(h, &["oteryn:item.tibia.i3391"]).await
}

async fn crystal_wand(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    const QUEST: &str = "oteryn:quest.crystal_wand_quest";
    cross_expertise_door(owner, admitted, CRYSTAL_WAND_GATE, 1, 60).await?;
    walk_to(owner, admitted, CRYSTAL_WAND_PARCHMENT, 1).await?;
    assert_eq!(
        use_object(owner, admitted, CRYSTAL_WAND_PARCHMENT, 1).await?,
        UseDisposition::Rejected
    );
    let parchment: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts
          WHERE transition_key='oteryn:quest-callback/crystal-wand-twinkiller'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(parchment, 0);
    assert!(!completed(owner, admitted, QUEST).await?);
    for (x, finishes) in [(32479, false), (32481, true)] {
        let chest = p(x, 31611, 15);
        walk_to(owner, admitted, chest, 1).await?;
        reward(owner, admitted, chest, 1).await?;
        assert_eq!(completed(owner, admitted, QUEST).await?, finishes);
    }
    let children: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key, i.quantity FROM game_item_nested_entries e
         JOIN game_item_instances i USING(item_instance_id)
         JOIN game_reward_claim_mint_receipts r ON r.item_instance_id=e.parent_item_instance_id
         WHERE r.claim_production_key='oteryn:reward-claim.kv.crystalwand2'
         ORDER BY e.placement_ordinal LIMIT 3",
    ).fetch_all(&h.pool).await?;
    assert_eq!(children, [("oteryn:item.tibia.i11609".into(), 1), ("oteryn:item.tibia.i2835".into(), 1)]);
    assert_minted(h, &["oteryn:item.tibia.i2853", "oteryn:item.tibia.i3068"]).await
}

async fn quest_tracks(h: &Harness, quest: &str) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT track_key, value FROM game_character_quest_tracks
          WHERE quest_key=$1 ORDER BY track_key LIMIT 32",
    )
    .bind(quest)
    .fetch_all(&h.pool)
    .await?)
}

fn claimed(markers: &[&str]) -> Vec<(String, i64)> {
    markers
        .iter()
        .map(|marker| (format!("oteryn:quest-progress/kv/{marker}/claimed"), 1))
        .collect()
}

/// Walk to each reward in order and claim it once; the quest completes with the last one
/// only when `completes`.
async fn claim_in_order(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    quest: &str,
    rewards: &[Position],
    ordinal: u8,
    completes: bool,
) -> TestResult {
    assert!(!completed(owner, admitted, quest).await?);
    for (index, reward_at) in rewards.iter().enumerate() {
        walk_to(owner, admitted, *reward_at, 1).await?;
        reward(owner, admitted, *reward_at, ordinal).await?;
        assert_eq!(
            completed(owner, admitted, quest).await?,
            completes && index + 1 == rewards.len(),
            "{quest} after the claim at {reward_at:?}"
        );
    }
    Ok(())
}

/// A single-claim quest: the claim mints its reward and writes no quest state.
async fn single_claim(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    quest: &str,
    reward_at: Position,
    ordinal: u8,
    minted: &[(&str, i64)],
) -> TestResult {
    claim_in_order(owner, admitted, quest, &[reward_at], ordinal, false).await?;
    assert_minted_quantities(h, minted).await?;
    assert_eq!(quest_tracks(h, quest).await?, vec![]);
    Ok(())
}

async fn assert_minted_quantities(h: &Harness, expected: &[(&str, i64)]) -> TestResult {
    let keys: Vec<&str> = expected.iter().map(|(key, _)| *key).collect();
    let items: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key, r.quantity
           FROM game_reward_claim_mint_receipts r
           JOIN game_item_instances i USING (item_instance_id)
          WHERE i.definition_production_key = ANY($1)
          ORDER BY i.definition_production_key",
    )
    .bind(&keys)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        items,
        expected
            .iter()
            .map(|(key, quantity)| (key.to_string(), *quantity))
            .collect::<Vec<_>>()
    );
    Ok(())
}

async fn demona_ring(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    const QUEST: &str = "oteryn:quest.demona_ring_quest";
    cross_expertise_door(owner, admitted, CRYSTAL_WAND_GATE, 1, 60).await?;
    claim_in_order(owner, admitted, QUEST, &DEMONA_RINGS, 1, true).await?;
    assert_minted(h, &["oteryn:item.tibia.i3049", "oteryn:item.tibia.i3051"]).await?;
    assert_eq!(
        quest_tracks(h, QUEST).await?,
        claimed(&["demonaring1", "demonaring2"])
    );
    Ok(())
}

async fn double_hero(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    const QUEST: &str = "oteryn:quest.double_hero_quest";
    claim_in_order(owner, admitted, QUEST, &DOUBLE_HERO_CHESTS, 1, true).await?;
    assert_minted(h, &["oteryn:item.tibia.i3039", "oteryn:item.tibia.i3093"]).await?;
    assert_eq!(
        quest_tracks(h, QUEST).await?,
        claimed(&["doublehero1", "doublehero2"])
    );
    Ok(())
}

async fn doublet(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    // Crystal's chest.lua binds the doublet's unique id to the wooden floor (item 408) under
    // the barrel, so the claim is the tile's ground.
    // The trapdoor west of the start drops onto the cellar ladder.
    step(owner, admitted, StepDirection::West).await?;
    assert_eq!(at(owner, admitted).await?, p(32080, 32181, 8));
    single_claim(
        owner,
        admitted,
        h,
        "oteryn:quest.doublet_quest",
        DOUBLET_BARREL,
        0,
        &[("oteryn:item.tibia.i3379", 1)],
    )
    .await
}

async fn outfit_npc(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: &str,
    offset: (i32, i32),
    phrases: &[&str],
) -> TestResult {
    use super::classic_quests_fixtures::{install_with_offsets, talk};
    use oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1;

    let mut selected = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    selected.push(CAPABILITY_NPC_SERVICE_V1);
    selected.sort_unstable();
    selected.dedup();
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &selected,
        )
        .ok_or("outfit NPC talk capability")?;
    let [npc] = install_with_offsets(owner, admitted, [npc], Some([offset])).await?;
    for (index, phrase) in phrases.iter().enumerate() {
        talk(owner, admitted, npc, 50 + u64::try_from(index)?, phrase).await?;
    }
    Ok(())
}

async fn druid_outfits(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    const ADDONS: &str = "oteryn:quest.outfit_and_addon_quests";
    const HAT: &str = "oteryn:quest-progress/quest/u7_8/druid_outfits/druid_hat_addon";
    const DOOR: &str = "oteryn:quest-progress/quest/u7_8/druid_outfits/druid_amulet_door";
    assert_eq!(
        use_object(owner, admitted, DRUID_AMULET_DOOR, 1).await?,
        UseDisposition::Locked,
        "the amulet door stays shut before Ceiron's task"
    );
    // Ceiron's chain task follows the completed hat errands.
    super::rottin_rewards_fixtures::seed_tracks(h, owner, admitted, &[(HAT, 6)]).await?;
    outfit_npc(
        owner,
        admitted,
        "oteryn:npc.ceiron",
        (0, -1),
        &["hi", "task", "yes"],
    )
    .await?;
    assert_eq!(
        quest_tracks(h, ADDONS).await?,
        vec![(DOOR.to_owned(), 1), (HAT.to_owned(), 7)]
    );
    assert_eq!(
        use_object(owner, admitted, DRUID_AMULET_DOOR, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(at(owner, admitted).await?, DRUID_AMULET_DOOR);
    outfit_chest(owner, admitted, h, DRUID_CHAIN, "oteryn:item.tibia.i5940").await?;
    assert_eq!(
        quest_tracks(h, ADDONS).await?,
        vec![
            (DOOR.to_owned(), 1),
            (HAT.to_owned(), 7),
            (
                "oteryn:quest-progress/quest/u7_8/druid_outfits/wolf_tooth_chain".to_owned(),
                1
            ),
        ]
    );
    assert!(!completed(owner, admitted, "oteryn:quest.druid_outfits_quest").await?);
    Ok(())
}

/// Crystal's chest.lua outfit chests are once-only storage callbacks: the first USE mints the
/// item, a repeat fails the storage guard.
async fn outfit_chest(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    chest: Position,
    item: &str,
) -> TestResult {
    walk_to(owner, admitted, chest, 1).await?;
    assert_eq!(
        use_object(owner, admitted, chest, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        use_object(owner, admitted, chest, 1).await?,
        UseDisposition::Rejected,
        "the outfit chest at {chest:?} pays once"
    );
    let minted: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_instances WHERE definition_production_key=$1",
    )
    .bind(item)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(minted, 1, "{item}");
    Ok(())
}

async fn edron_goblin(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    const QUEST: &str = "oteryn:quest.edron_goblin_quest";
    // The hole east of the start drops into the goblin cave.
    step(owner, admitted, StepDirection::East).await?;
    assert_eq!(at(owner, admitted).await?, p(33102, 31822, 10));
    claim_in_order(owner, admitted, QUEST, &EDRON_GOBLIN_CHESTS, 1, true).await?;
    assert_minted(h, &["oteryn:item.tibia.i3054", "oteryn:item.tibia.i3409"]).await
}

async fn elephant_tusk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    single_claim(
        owner,
        admitted,
        h,
        "oteryn:quest.elephant_tusk_quest",
        ELEPHANT_TUSK_CHEST,
        1,
        &[("oteryn:item.tibia.i3044", 2)],
    )
    .await
}

async fn explorer_brooch(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    // Crystal's sewer grate USE descends one floor into the closed sewer passage.
    assert_eq!(
        use_object(owner, admitted, EXPLORER_BROOCH_GRATE, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        at(owner, admitted).await?,
        p(EXPLORER_BROOCH_GRATE.x, EXPLORER_BROOCH_GRATE.y, 10)
    );
    single_claim(
        owner,
        admitted,
        h,
        "oteryn:quest.explorer_brooch_quest",
        EXPLORER_BROOCH_BODY,
        1,
        &[("oteryn:item.tibia.i4871", 1)],
    )
    .await
}

async fn griffin_shield(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    const QUEST: &str = "oteryn:quest.griffin_shield_quest";
    cross_expertise_door(owner, admitted, CRYSTAL_WAND_GATE, 1, 60).await?;
    claim_in_order(owner, admitted, QUEST, &GRIFFIN_SHIELD_CHESTS, 1, true).await?;
    assert_minted(
        h,
        &[
            "oteryn:item.tibia.i3313",
            "oteryn:item.tibia.i3323",
            "oteryn:item.tibia.i3433",
        ],
    )
    .await?;
    assert_eq!(
        quest_tracks(h, QUEST).await?,
        claimed(&["griffinshield1", "griffinshield2", "griffinshield3"])
    );
    Ok(())
}

async fn heaven_blossom(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    single_claim(
        owner,
        admitted,
        h,
        "oteryn:quest.heaven_blossom_quest",
        HEAVEN_BLOSSOM_BARREL,
        1,
        &[("oteryn:item.tibia.i5921", 1)],
    )
    .await
}

async fn hunter_outfits(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    const ADDONS: &str = "oteryn:quest.outfit_and_addon_quests";
    assert_eq!(
        use_object(owner, admitted, HUNTER_HAT_DOOR, 2).await?,
        UseDisposition::Locked,
        "the crossbow door stays shut before Elane's task"
    );
    outfit_npc(
        owner,
        admitted,
        "oteryn:npc.elane",
        (0, 1),
        &["hi", "addon", "task", "yes", "yes"],
    )
    .await?;
    assert_eq!(
        quest_tracks(h, ADDONS).await?,
        vec![
            (
                "oteryn:quest-progress/outfit_quest/default_start".to_owned(),
                1
            ),
            (
                "oteryn:quest-progress/quest/u7_8/hunter_outfits/hunter_hat_addon".to_owned(),
                1
            ),
        ]
    );
    assert_eq!(
        use_object(owner, admitted, HUNTER_HAT_DOOR, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(at(owner, admitted).await?, HUNTER_HAT_DOOR);
    outfit_chest(
        owner,
        admitted,
        h,
        HUNTER_CROSSBOW,
        "oteryn:item.tibia.i5947",
    )
    .await?;
    assert_eq!(
        quest_tracks(h, ADDONS).await?,
        vec![
            (
                "oteryn:quest-progress/outfit_quest/default_start".to_owned(),
                1
            ),
            (
                "oteryn:quest-progress/quest/u7_8/hunter_outfits/elane_crossbow".to_owned(),
                1
            ),
            (
                "oteryn:quest-progress/quest/u7_8/hunter_outfits/hunter_hat_addon".to_owned(),
                1
            ),
        ]
    );
    assert!(!completed(owner, admitted, "oteryn:quest.hunter_outfits_quest").await?);
    Ok(())
}

async fn cross_expertise_door(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    gate: Position,
    ordinal: u8,
    level: u32,
) -> TestResult {
    let earn = super::questpc6_fibula_route_fixtures::level;
    earn(owner, admitted, level - 1).await?;
    assert_eq!(
        use_object(owner, admitted, gate, ordinal).await?,
        UseDisposition::Locked
    );
    earn(owner, admitted, level).await?;
    assert_eq!(
        use_object(owner, admitted, gate, ordinal).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        at(owner, admitted).await?,
        gate,
        "crossed the expertise door"
    );
    Ok(())
}

async fn medusa_shield(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    for (spawn, creature, command) in [
        (p(32987, 32405, 12), "oteryn:creature.vampire", 631),
        (p(33058, 32412, 10), "oteryn:creature.vampire", 632),
        (p(33024, 32390, 11), "oteryn:creature.demon_skeleton", 633),
    ] {
        approach(owner, admitted, spawn).await?;
        clear_guardian(owner, admitted, spawn, creature, command).await?;
    }

    relocate(owner, admitted, p(33036, 32398, 11)).await?;
    cross_expertise_door(owner, admitted, MEDUSA_GATE, 1, 60).await?;
    walk_to(owner, admitted, MEDUSA_CHEST, 1).await?;
    reward(owner, admitted, MEDUSA_CHEST, 2).await?;
    assert_bag_contents(
        h,
        "oteryn:item.tibia.i2853",
        &[
            "oteryn:item.tibia.i3324",
            "oteryn:item.tibia.i3436",
            "oteryn:item.tibia.i3567",
        ],
    )
    .await
}

async fn noble_armor(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::classic_quests_fixtures::{install_positions, talk};
    use oteryn_gameplay_quests::quest::world_callbacks::Offering;
    use oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1;

    let mut selected = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    selected.push(CAPABILITY_NPC_SERVICE_V1);
    selected.sort_unstable();
    selected.dedup();
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &selected,
        )
        .ok_or("Skjaar talk capability")?;
    let [npc] = install_positions(owner, admitted, ["oteryn:npc.skjaar"], [SKJAAR]).await?;
    let coins = Offering {
        position: at(owner, admitted).await?,
        item: "oteryn:item.tibia.i3035".into(),
        count: 10,
    };
    super::quest_world_callbacks_fixtures::input_item(
        owner,
        admitted.item_fence.ok_or("Skjaar fence")?,
        &coins,
        620,
        true,
    )
    .await?;
    sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT DO NOTHING")
        .execute(&h.pool)
        .await?;
    for (index, phrase) in ["hi", "key", "yes", "yes", "redips", "7", "black", "yes"]
        .into_iter()
        .enumerate()
    {
        talk(owner, admitted, npc, 50 + u64::try_from(index)?, phrase).await?;
    }
    let numbered_keys: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_item_keys WHERE key_number=3142")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(
        numbered_keys, 1,
        "Skjaar issues the key after the paid quiz"
    );

    super::questpc6_fibula_route_fixtures::level(owner, admitted, 35).await?;
    walk_to(owner, admitted, NOBLE_ARMOR_GATE, 1).await?;
    assert_eq!(
        use_object(owner, admitted, NOBLE_ARMOR_GATE, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(at(owner, admitted).await?, NOBLE_ARMOR_GATE);
    walk_to(owner, admitted, NOBLE_ARMOR_CRYPT, 1).await?;
    use_carried_key(owner, admitted, h, NOBLE_ARMOR_CRYPT, 3142).await?;
    walk_to(owner, admitted, NOBLE_ARMOR_CRYPT, 0).await?;
    for chest in [p(32451, 32048, 8), p(32455, 32048, 8)] {
        walk_to(owner, admitted, chest, 1).await?;
        reward(owner, admitted, chest, 1).await?;
    }
    assert_minted(h, &["oteryn:item.tibia.i3380", "oteryn:item.tibia.i3385"]).await
}

async fn orc_fortress(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let level = super::questpc6_fibula_route_fixtures::level;
    level(owner, admitted, 39).await?;
    assert_eq!(
        use_object(owner, admitted, ORC_FORTRESS_GATE, 1).await?,
        UseDisposition::Locked
    );
    level(owner, admitted, 40).await?;
    assert_eq!(
        use_object(owner, admitted, ORC_FORTRESS_GATE, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(at(owner, admitted).await?, ORC_FORTRESS_GATE);
    for x in [32980, 32981, 32985] {
        let chest = p(x, 31727, 9);
        walk_to(owner, admitted, chest, 1).await?;
        reward(owner, admitted, chest, 1).await?;
    }
    assert_minted(
        h,
        &[
            "oteryn:item.tibia.i3280",
            "oteryn:item.tibia.i3318",
            "oteryn:item.tibia.i3370",
        ],
    )
    .await
}

async fn vampire_shield(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    for (spawn, command) in [
        (p(33138, 31600, 12), 640),
        (p(33114, 31674, 13), 641),
        (p(33196, 31671, 14), 642),
    ] {
        let before = admitted.continuity.next_command_id;
        walk_to(owner, admitted, spawn, 1).await?;
        assert!(
            admitted.continuity.next_command_id > before,
            "walk to {spawn:?}"
        );
        clear_guardian(owner, admitted, spawn, "oteryn:creature.hero", command).await?;
    }

    walk_to(owner, admitted, p(33190, 31683, 14), 0).await?;
    let bag = p(33188, 31682, 14);
    walk_to(owner, admitted, bag, 1).await?;
    reward(owner, admitted, bag, 1).await?;
    walk_to(owner, admitted, p(33190, 31683, 14), 0).await?;
    cross_expertise_door(owner, admitted, VAMPIRE_GATE, 1, 70).await?;
    for x in [33189, 33195] {
        let chest = p(x, 31688, 14);
        walk_to(owner, admitted, chest, 1).await?;
        reward(owner, admitted, chest, 1).await?;
    }
    assert_minted(h, &["oteryn:item.tibia.i3302", "oteryn:item.tibia.i3434"]).await?;
    assert_bag_contents(
        h,
        "oteryn:item.tibia.i2853",
        &[
            "oteryn:item.tibia.i3027",
            "oteryn:item.tibia.i3058",
            "oteryn:item.tibia.i3078",
        ],
    )
    .await
}

async fn waterfall_pool(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use crate::content::{CollisionClass, LogicalCell};

    for cell in [
        LogicalCell {
            x: 32966,
            y: 32626,
            z: 5,
        }, // Cliff trigger under border 4634.
        LogicalCell {
            x: 32967,
            y: 32630,
            z: 7,
        }, // Lower-water bank on ground 4597.
    ] {
        assert_eq!(
            owner
                .movement_cells
                .index()
                .lookup(owner.movement_cells.scope(), cell),
            Ok(CollisionClass::Blocked),
            "pinned Waterfall collision at {cell:?}"
        );
    }
    assert_eq!(at(owner, admitted).await?, WATERFALL_UPPER_POOL);

    // The jump from the top: the hole east of it drops onto the blocked cliff trigger, whose
    // callback carries the player on into the pool.
    relocate(owner, admitted, p(32965, 32626, 4)).await?;
    step(owner, admitted, StepDirection::East).await?;
    assert_eq!(at(owner, admitted).await?, WATERFALL_UPPER_POOL);

    // The floor-down tiles at z=5 and z=6 land on the splash tile at z=7.
    walk_to(owner, admitted, p(32968, 32629, 5), 0).await?;
    step(owner, admitted, StepDirection::South).await?;
    let splash = p(32968, 32630, 7);
    assert_eq!(at(owner, admitted).await?, splash);
    // The blocked cave-entry source is a stateless STEP portal to the cave landing.
    expect_step(
        owner,
        admitted,
        StepDirection::North,
        StepDisposition::Moved,
    )
    .await?;
    let cave_landing = p(32968, 32631, 8);
    assert_eq!(at(owner, admitted).await?, cave_landing);

    let chest = p(32970, 32646, 8);
    walk_to(owner, admitted, chest, 1).await?;
    reward(owner, admitted, chest, 1).await?;
    assert_bag_contents(
        h,
        "oteryn:item.tibia.i5926",
        &["oteryn:item.tibia.i3097", "oteryn:item.tibia.i6096"],
    )
    .await?;

    walk_to(owner, admitted, p(32967, 32631, 8), 0).await?;
    step(owner, admitted, StepDirection::North).await?;
    assert_eq!(at(owner, admitted).await?, p(32971, 32620, 8));
    Ok(())
}

async fn assert_bag_contents(h: &Harness, bag: &str, expected: &[&str]) -> TestResult {
    assert_minted(h, &[bag]).await?;
    let contents: Vec<(String, i64)> = sqlx::query_as(
        "SELECT child.definition_production_key, child.quantity
           FROM game_reward_claim_mint_receipts r
           JOIN game_item_instances parent USING (item_instance_id)
           JOIN game_item_nested_entries e ON e.parent_item_instance_id=parent.item_instance_id
           JOIN game_item_instances child ON child.item_instance_id=e.item_instance_id
          WHERE parent.definition_production_key=$1
          ORDER BY child.definition_production_key",
    )
    .bind(bag)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        contents,
        expected
            .iter()
            .map(|item| (item.to_string(), 1))
            .collect::<Vec<_>>()
    );
    Ok(())
}

async fn assert_minted(h: &Harness, expected: &[&str]) -> TestResult {
    let items: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key, r.quantity
           FROM game_reward_claim_mint_receipts r
           JOIN game_item_instances i USING (item_instance_id)
          WHERE i.definition_production_key = ANY($1)
          ORDER BY i.definition_production_key",
    )
    .bind(expected)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        items,
        expected
            .iter()
            .map(|item| (item.to_string(), 1))
            .collect::<Vec<_>>()
    );
    Ok(())
}

pub(super) fn walkable(owner: &ComposedFreshAdmission<'_, '_, '_>, at: Position) -> bool {
    use crate::content::{CollisionClass, LogicalCell};
    owner.movement_cells.index().lookup(
        owner.movement_cells.scope(),
        LogicalCell {
            x: i32::from(at.x),
            y: i32::from(at.y),
            z: -i32::from(at.floor),
        },
    ) == Ok(CollisionClass::Walkable)
        // A quest chest sends the player back to the tile it came from.
        && owner
            .bundle_map()
            .is_none_or(|map| !map.facts.qualification_walks_back(tile(at)))
}

/// The pacing clock runs on real time, which the rewound owner clock does not reach. A claim
/// whose holder is gone frees it, as when a connection ends in the middle of a STEP.
async fn rest_pace(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    let held = owner.states.attack.lock().await.begin_step(
        admitted.runtime_actor.ok_or("route actor")?,
        &std::sync::Arc::new(()),
        tokio::time::Instant::now() + std::time::Duration::from_secs(60),
    );
    assert_eq!(held, None, "an earlier STEP still holds the pacing clock");
    Ok(())
}

pub(super) async fn walk_to(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    target: Position,
    reach: u16,
) -> TestResult<usize> {
    use crate::map::floor::{Ground, resolve_landing};
    use crate::movement::CardinalStep;
    use std::collections::{BTreeMap, VecDeque};
    let origin = at(owner, admitted).await?;
    let map = owner.bundle_map().ok_or("route map")?;
    let directions = [
        (CardinalStep::North, StepDirection::North),
        (CardinalStep::East, StepDirection::East),
        (CardinalStep::South, StepDirection::South),
        (CardinalStep::West, StepDirection::West),
        (CardinalStep::NorthEast, StepDirection::NorthEast),
        (CardinalStep::SouthEast, StepDirection::SouthEast),
        (CardinalStep::SouthWest, StepDirection::SouthWest),
        (CardinalStep::NorthWest, StepDirection::NorthWest),
    ];
    let mut queue = VecDeque::from([origin]);
    let mut seen = BTreeMap::from([(origin, None)]);
    // A player walks around the base map's energy fields (i2126, 100 damage each) and around
    // standing creatures, and tries such a tile only when no other route exists.
    let mut avoid_energy = true;
    let standing: std::collections::BTreeSet<_> = {
        let entities = owner.runtime.lock().await.visible_entities();
        entities
            .creatures
            .iter()
            .chain(&entities.npcs)
            .map(|c| {
                let at = c.position;
                (at.x, at.y, -i32::from(at.floor))
            })
            .collect()
    };
    let goal = loop {
        let Some(point) = queue.pop_front() else {
            if !avoid_energy {
                return Err(format!("no source route from {origin:?} to {target:?}").into());
            }
            avoid_energy = false;
            queue.push_back(origin);
            seen = BTreeMap::from([(origin, None)]);
            continue;
        };
        if point.floor == target.floor
            && point.x.abs_diff(target.x).max(point.y.abs_diff(target.y)) <= reach
        {
            break point;
        }
        let cell = (
            i32::from(point.x),
            i32::from(point.y),
            -i32::from(point.floor),
        );
        for (cardinal, direction) in directions {
            let Ok((x, y, z)) = resolve_landing(
                &map.floors,
                |(x, y, z)| {
                    let Some((x, y, z)) = u16::try_from(x)
                        .ok()
                        .zip(u16::try_from(y).ok())
                        .zip(i8::try_from(z).ok())
                        .map(|((x, y), z)| (x, y, z))
                    else {
                        return Ground::Absent;
                    };
                    let at = p(x, y, z);
                    if walkable(owner, at) {
                        Ground::Walkable
                    } else if map.overlay.base().tile(x, y, -z).is_some() {
                        Ground::Blocked
                    } else {
                        Ground::Absent
                    }
                },
                |_| true,
                cell,
                cardinal,
            ) else {
                continue;
            };
            let next = p(x.try_into()?, y.try_into()?, z.try_into()?);
            if let std::collections::btree_map::Entry::Vacant(entry) = seen.entry(next)
                && !(avoid_energy
                    && (has(owner, next, 2126).unwrap_or(false)
                        || standing.contains(&(
                            i32::from(next.x),
                            i32::from(next.y),
                            i32::from(next.floor),
                        ))))
            {
                entry.insert(Some((point, direction)));
                queue.push_back(next);
            }
        }
    };
    let mut path = Vec::new();
    let mut cursor = goal;
    while let Some((previous, direction)) = seen[&cursor] {
        path.push((cursor, direction));
        cursor = previous;
    }
    let mut fire_fields = 0;
    let mut shown = None;
    for (position, direction) in path.into_iter().rev() {
        // Diagnostic: a STEP refused as dead does not say where the health went.
        let vitals = {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            crate::gameplay_transport::actor_spell::observe_vitals(
                &runtime,
                &states,
                admitted.runtime_actor.ok_or("route actor")?,
                admitted.game_session_id,
            )
            .map(|(_, vitals)| vitals)
        };
        if vitals != shown {
            eprintln!("walk_to before {direction:?} to {position:?}: {vitals:?}");
            shown = vitals;
        }
        rest_pace(owner, admitted).await?;
        step(owner, admitted, direction).await?;
        assert_eq!(at(owner, admitted).await?, position);
        if has(owner, position, 2123)? || has(owner, position, 2124)? || has(owner, position, 2125)?
        {
            fire_fields += 1;
        }
    }
    Ok(fire_fields)
}

async fn corpse(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    route: &str,
) -> TestResult {
    const QUEST: &str = "oteryn:quest.dragon_corpse_quest";
    // The fire fields of the cave burn whoever crosses them; 185 health does not reach the chest.
    super::questpc6_fibula_route_fixtures::level(owner, admitted, 25).await?;
    let fence = admitted.item_fence.ok_or("corpse tool fence")?;
    for (n, item) in [(901, 3457), (902, 3453)] {
        super::quest_world_callbacks_fixtures::input_item(
            owner,
            fence,
            &oteryn_gameplay_quests::quest::world_callbacks::Offering {
                position: start("corpse")?,
                item: format!("oteryn:item.tibia.i{item}"),
                count: 1,
            },
            n,
            true,
        )
        .await?;
    }
    step(owner, admitted, StepDirection::West).await?;
    step(owner, admitted, StepDirection::West).await?;
    assert_eq!(at(owner, admitted).await?, p(32145, 32207, 8));
    if route == "corpse-predecessor" {
        let hash = oteryn_gameplay_quests::quest::npc_rules::fixture_dragon_corpse_predecessor();
        let mut save = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *save)
            .await?;
        let character = fence.character_id.as_bytes().as_slice();
        for statement in [
            "UPDATE game_character_quest_states SET pinned_content_revision='content-main-era', definition_hash=$1 WHERE quest_key=$2 AND character_id=encode($3,'hex')::uuid",
            "UPDATE game_character_quest_receipts SET pinned_content_revision='content-main-era', definition_hash=$1 WHERE quest_key=$2 AND character_id=encode($3,'hex')::uuid",
        ] {
            let updated = sqlx::query(statement)
                .bind(hash.as_slice())
                .bind(QUEST)
                .bind(character)
                .execute(&mut *save)
                .await?;
            assert_eq!(updated.rows_affected(), 1);
        }
        save.commit().await?;
    }
    let hole = p(32166, 32216, 8);
    walk_to(owner, admitted, hole, 0).await?;
    assert_eq!(at(owner, admitted).await?, hole);
    if route == "corpse-shovel-rollback" {
        return corpse_tool_rollback(owner, admitted, h, 3457, hole, 0).await;
    }
    assert_eq!(
        use_tool(owner, admitted, 3457, hole, 0, 0).await?,
        UseDisposition::Committed
    );
    assert!(has(owner, hole, 594)?);
    let shovel_credit: Option<i64> = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks WHERE quest_key=$1 AND track_key=$2 AND character_id=encode($3,'hex')::uuid",
    )
    .bind(QUEST)
    .bind("oteryn:quest-progress/chosen-source/dragon_corpse_quest/s2/shoveled")
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_optional(&h.pool)
    .await?;
    assert_eq!(shovel_credit, Some(1));
    walk_to(owner, admitted, p(32167, 32216, 8), 0).await?;
    step(owner, admitted, StepDirection::West).await?;
    assert_eq!(at(owner, admitted).await?, p(32166, 32216, 9));
    for x in 32170..=32172 {
        let wheat = p(x, 32214, 9);
        walk_to(owner, admitted, wheat, 1).await?;
        if route == "corpse-scythe-rollback" {
            return corpse_tool_rollback(owner, admitted, h, 3453, wheat, 1).await;
        }
        assert_eq!(
            use_tool(owner, admitted, 3453, wheat, 1, 0).await?,
            UseDisposition::Committed
        );
        assert!(has(owner, wheat, 3651)?);
    }
    let fire_fields = walk_to(owner, admitted, p(32178, 32224, 9), 0).await?;
    assert!(
        fire_fields > 0,
        "the route must cross the native fire fields"
    );
    let state = owner
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    for stage in ["s1", "s2/shoveled", "s2", "s3"] {
        assert_eq!(
            state.tracks().get(&format!(
                "oteryn:quest-progress/chosen-source/dragon_corpse_quest/{stage}"
            )),
            Some(&1),
            "stage {stage}"
        );
    }
    assert!(!completed(owner, admitted, QUEST).await?);
    reward(owner, admitted, p(32179, 32224, 9), 1).await?;
    assert!(completed(owner, admitted, QUEST).await?);
    let children: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity FROM game_reward_claim_mint_receipts r
         JOIN game_item_nested_entries e ON e.parent_item_instance_id=r.item_instance_id
         JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id
         ORDER BY i.definition_production_key LIMIT 3",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        children,
        [
            ("oteryn:item.tibia.i3374".into(), 1),
            ("oteryn:item.tibia.i3430".into(), 1)
        ]
    );
    Ok(())
}

async fn corpse_tool_rollback(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    tool: u16,
    position: Position,
    ordinal: u8,
) -> TestResult {
    sqlx::raw_sql(
        "CREATE SEQUENCE refused_terrain_credit;
         CREATE FUNCTION refuse_terrain_credit() RETURNS trigger LANGUAGE plpgsql
         SECURITY DEFINER SET search_path=public,pg_temp AS $$
         BEGIN
             PERFORM nextval('refused_terrain_credit');
             RAISE EXCEPTION 'injected Dragon Corpse credit write failure';
         END $$;
         CREATE TRIGGER refuse_terrain_credit BEFORE INSERT ON game_character_quest_receipts
         FOR EACH ROW WHEN (NEW.transition_key LIKE 'oteryn:quest-terrain-use/dragon-corpse-%')
         EXECUTE FUNCTION refuse_terrain_credit();",
    )
    .execute(&h.pool)
    .await?;
    let command = admitted.continuity.next_command_id.to_string();
    let session = admitted.game_session_id;
    let result = use_tool(owner, admitted, tool, position, ordinal, 0).await;
    let attempted: bool = sqlx::query_scalar("SELECT is_called FROM refused_terrain_credit")
        .fetch_one(&h.pool)
        .await?;
    assert!(
        attempted,
        "the real USE must attempt to persist its quest credit"
    );
    let (terrain, craft): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_terrain_tool_receipts
                   WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric),
                (SELECT count(*) FROM game_item_craft_records
                   WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric)",
    )
    .bind(session.as_bytes().as_slice())
    .bind(command)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        (terrain, craft),
        (0, 0),
        "a failed quest write must roll back the native tool USE"
    );
    assert!(!matches!(result, Ok(UseDisposition::Committed)));
    Ok(())
}

async fn devil(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    const QUEST: &str = "oteryn:quest.devil_helmet_quest";
    let first_key = p(32576, 32216, 15);
    reward(owner, admitted, first_key, 1).await?;
    keyed_door(owner, admitted, h, p(32592, 32102, 14), 3667).await?;
    let cache = p(32589, 32100, 14);
    walk_to(owner, admitted, cache, 1).await?;
    // The source tile places a fire field above the cache containing key 3610.
    assert!(has(owner, cache, 2123)?);
    assert_eq!(
        use_object(owner, admitted, cache, 0).await?,
        UseDisposition::NothingToUse,
        "the covered cache must not grant a key"
    );
    q6::remove_field(owner, cache)?;
    reward(owner, admitted, cache, 0).await?;

    // The plate and grate are on different branches. Admit the player holding
    // the plate at that branch, while the same claimant continues via the grate.
    let fence = admitted.item_fence.ok_or("sewer fence")?;
    let peer = super::private_channel_peers::active_peer(
        h,
        owner,
        fence,
        350,
        *owner.world_id.as_bytes(),
        "Plate Holder",
    )
    .await?;
    let plate_start = p(32468, 32118, 14);
    let holder = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime
            .reserve_fresh_session(peer.game_session_id)
            .map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                actor,
                super::quest_world_callbacks_fixtures::local(plate_start),
            )
            .map_err(debug)?;
        actor
    };
    super::bind_admitted_lease(&owner.runtime, holder, peer).await?;
    sqlx::query(
        "INSERT INTO game_character_equipment_state(character_id, revision)
         VALUES (encode($1, 'hex')::uuid, 1) ON CONFLICT (character_id) DO NOTHING",
    )
    .bind(peer.character_id.as_bytes().as_slice())
    .execute(&h.pool)
    .await?;
    let mut plate_holder = *admitted;
    plate_holder.game_session_id = peer.game_session_id;
    plate_holder.item_fence = Some(peer);
    plate_holder.runtime_actor = Some(holder);
    owner.admit_progression_session(&mut plate_holder).await;
    {
        let runtime = owner.runtime.lock().await;
        let mut actors = owner.states.spell_states.lock().await;
        let claimant = admitted.runtime_actor.ok_or("sewer claimant")?;
        let facts = actors
            .get(&runtime, claimant, admitted.game_session_id)
            .ok_or("sewer claimant vitals")?
            .character_facts();
        actors
            .initialize(
                &runtime,
                holder,
                peer.game_session_id,
                facts,
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("plate holder vitals")?;
    }
    let sewer = p(32482, 32170, 14);
    assert!(!has(owner, sewer, 435)?);
    let (moved, _) = owner
        .paced_step(holder, peer.game_session_id, StepDirection::South)
        .await;
    assert_eq!(moved.disposition, StepDisposition::Moved);
    assert_eq!(at(owner, &plate_holder).await?, p(32468, 32119, 14));
    assert!(has(owner, sewer, 435)?);
    approach(owner, admitted, sewer).await?;
    let (reply, _) = super::pressure_plate_sewer_fixtures::use_sewer(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        tile(sewer),
    )
    .await?;
    assert_eq!(
        decode_use_result(&reply).map_err(debug)?,
        UseDisposition::Committed
    );
    assert_eq!(at(owner, admitted).await?, p(32482, 32170, 15));
    assert!(has(owner, sewer, 435)?);
    owner.clock_origin -= std::time::Duration::from_millis(500);
    let (moved, _) = owner
        .paced_step(holder, peer.game_session_id, StepDirection::North)
        .await;
    assert_eq!(moved.disposition, StepDisposition::Moved);
    assert_eq!(at(owner, &plate_holder).await?, plate_start);
    assert!(!has(owner, sewer, 435)?);

    let gate = p(32479, 32174, 15);
    walk_to(owner, admitted, gate, 1).await?;
    for (level, expected) in [
        (29, UseDisposition::Locked),
        (30, UseDisposition::Committed),
    ] {
        super::questpc6_fibula_route_fixtures::level(owner, admitted, level).await?;
        assert_eq!(use_object(owner, admitted, gate, 1).await?, expected);
    }
    walk_to(owner, admitted, gate, 0).await?;
    let ladder = p(32469, 32169, 15);
    walk_to(owner, admitted, ladder, 0).await?;
    assert_eq!(
        use_object(owner, admitted, ladder, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(at(owner, admitted).await?.floor, -14);
    let upper = p(32462, 32153, 14);
    walk_to(owner, admitted, upper, 1).await?;
    use_carried_key(owner, admitted, h, upper, 3610).await?;
    // The north-facing stairs send a descent one tile south of the trapdoor.
    walk_to(owner, admitted, p(32461, 32156, 15), 0).await?;
    for (index, carrier) in [
        p(32459, 32144, 15),
        p(32465, 32148, 15),
        p(32466, 32148, 15),
    ]
    .into_iter()
    .enumerate()
    {
        walk_to(owner, admitted, carrier, 1).await?;
        reward(owner, admitted, carrier, 1).await?;
        assert_eq!(completed(owner, admitted, QUEST).await?, index == 2);
    }
    keyed_door(owner, admitted, h, p(32462, 32151, 15), 3610).await?;
    let rewards: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key,i.quantity FROM game_reward_claim_mint_receipts r
         JOIN game_item_instances i USING (item_instance_id)
         WHERE i.definition_production_key <> 'oteryn:item.tibia.i2969'
         ORDER BY i.definition_production_key LIMIT 4",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        rewards,
        [
            ("oteryn:item.tibia.i3029".into(), 4),
            ("oteryn:item.tibia.i3269".into(), 1),
            ("oteryn:item.tibia.i3356".into(), 1)
        ]
    );
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyDoorFault {
    CommitAcknowledgement,
    Rollback,
    RollbackAtGrace,
}

async fn key_door_recovery(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    h: &Harness,
    fault: KeyDoorFault,
) -> TestResult {
    let roll_back = fault != KeyDoorFault::CommitAcknowledgement;
    use super::item_craft_fixtures::{ExchangeOperands, exchange_for_receipt};
    use crate::durability::quest_state::native_doors::{
        with_native_door_commit_transport_loss, with_stalled_native_door_commit,
    };
    use oteryn_protocol_oteryn::item_view::ItemHandle;
    use oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT;
    use std::time::Duration;

    eprintln!("key-door recovery fixture database created");
    let door = p(32676, 31671, 10);
    let key = "oteryn:item.tibia.i2972";
    super::outlaw_camp_treasure_fixtures::seed_carried_key(h, key, 3012).await?;
    approach(owner, &admitted, door).await?;
    let source = owner
        .active_generation
        .and_then(crate::content::ActiveGeneration::native_gameplay)
        .and_then(NativeGameplayState::item_index)
        .and_then(|index| index.definition_ref("Item", key, index.revision(key)?))
        .ok_or("carried numbered key definition")?;
    let ingress = &owner.states.command_ingress;
    ingress.admit(admitted.game_session_id);
    assert!(!walkable(owner, door));
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(ItemHandle::new(1).ok_or("placeholder handle")?),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(target(owner, door, 1)?)),
        use_with_position: None,
    })
    .map_err(debug)?;
    let ordinal = admitted.continuity.next_command_id;
    let exchange = exchange_for_receipt(
        owner,
        admitted,
        ordinal,
        &payload,
        ExchangeOperands {
            current_source: Some(source),
            ..Default::default()
        },
    );
    let (exchanged, reached) = if roll_back {
        with_native_door_commit_transport_loss(exchange).await
    } else {
        with_stalled_native_door_commit(exchange).await
    };
    let (lost, immediate, actual) = exchanged?;
    assert!(reached, "actual numbered-door quest COMMIT response held");
    assert_eq!(immediate, None);
    assert!(
        !walkable(owner, door),
        "the shared movement index must block other players before quest receipt recovery"
    );
    super::maintain_ready(owner.root).await?;
    if fault == KeyDoorFault::RollbackAtGrace {
        super::seed_control_loss(
            &h.pool,
            &owner.runtime,
            lost.runtime_actor.ok_or("door actor")?,
            lost.game_session_id,
            -1,
        )
        .await?;
    } else {
        assert_eq!(
            owner
                .lose_control_for_cause(lost, Duration::ZERO, None)
                .await,
            crate::gameplay_transport::connection::ControlLossResult::Recorded
        );
    }
    let (original, retained, _) = ingress
        .pending_use_receipt(lost.game_session_id, lost.item_fence)
        .flatten()
        .ok_or("numbered-door USE binding")?;
    assert_eq!(retained, actual);
    sqlx::query(
        "ALTER TABLE game_character_quest_receipts RENAME TO unreadable_door_quest_receipts",
    )
    .execute(&h.pool)
    .await?;
    let unavailable = owner.recover_pending_use_receipt(&lost).await;
    sqlx::query(
        "ALTER TABLE unreadable_door_quest_receipts RENAME TO game_character_quest_receipts",
    )
    .execute(&h.pool)
    .await?;
    assert_eq!(unavailable, None);
    assert!(ingress.pending_reconciliation(original));
    assert!(
        !walkable(owner, door),
        "the shared movement index must block other players while the receipt is unreadable"
    );
    if fault == KeyDoorFault::RollbackAtGrace {
        use crate::gameplay_transport::connection::GraceExpiryResult;
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(30), owner.expire_control_loss(lost)).await?,
            GraceExpiryResult::Released,
        );
        assert!(
            !walkable(owner, door),
            "grace expiry must settle an absent quest transition"
        );
        return Ok(());
    }
    let (_, replay) = if roll_back {
        let replay = super::item_mutation_receipt::recover(owner, lost, original).await?;
        assert!(
            !walkable(owner, door),
            "confirmed absence must roll back the live opening"
        );
        replay
    } else {
        super::item_mutation_receipt::resume_replay_command(
            owner,
            lost,
            original,
            COMMAND_TYPE_USE_INTENT,
            &actual,
            lost.continuity.server_sequence,
        )
        .await?
    };
    assert_eq!(
        decode_use_result(&replay).map_err(debug)?,
        if roll_back {
            UseDisposition::Rejected
        } else {
            UseDisposition::Committed
        }
    );
    assert_eq!(
        walkable(owner, door),
        !roll_back,
        "live door must agree with the proven quest outcome"
    );
    assert!(!ingress.pending_reconciliation(original));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE transition_key = 'oteryn:quest-door-use/m01c-draconia-32676-31671'")
        .fetch_one(&h.pool).await?;
    assert_eq!(count, i64::from(!roll_back));
    Ok(())
}

// The classic startup table binds 3666 and 3667 to different Mintwallin doors.
// Keep the character and inventory across the disjoint native crops.
async fn q4_access(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    route: &str,
) -> TestResult {
    let (chest, ordinal, claim, item) = match route {
        "mad-mage" => {
            super::questpc6_fibula_route_fixtures::level(owner, admitted, 40).await?;
            step(owner, admitted, StepDirection::West).await?;
            assert_eq!(
                super::m01b_explore_fixtures::prison_entry::counts(h).await?,
                (1, 1, 0)
            );
            relocate(owner, admitted, p(32578, 32198, 15)).await?;
            // Prisoner dialogue and payment have their own source scenario.
            super::outlaw_camp_treasure_fixtures::seed_carried_key(
                h,
                "oteryn:item.tibia.i2969",
                3666,
            )
            .await?;
            let door = p(32578, 32197, 15);
            assert_eq!(
                use_object(owner, admitted, door, 1).await?,
                UseDisposition::Locked
            );
            use_carried_key(owner, admitted, h, door, 3666).await?;
            walk_to(owner, admitted, p(32578, 32196, 15), 0).await?;
            relocate(owner, admitted, p(32568, 32197, 14)).await?;
            (p(32578, 32195, 14), 1, "kv.madmageroom1", 3014)
        }
        "mintwallin" => {
            reward(owner, admitted, p(32576, 32216, 15), 1).await?;
            relocate(owner, admitted, p(32599, 32105, 14)).await?;
            let lever = p(32600, 32105, 14);
            let wall = p(32599, 32104, 14);
            assert!(has(owner, wall, 1271)?);
            assert_eq!(
                use_object(owner, admitted, lever, 1).await?,
                UseDisposition::Committed
            );
            assert!(!has(owner, wall, 1271)?);
            walk_to(owner, admitted, p(32599, 32103, 14), 0).await?;
            let door = p(32592, 32102, 14);
            walk_to(owner, admitted, door, 1).await?;
            assert_eq!(
                use_object(owner, admitted, door, 1).await?,
                UseDisposition::Locked
            );
            use_carried_key(owner, admitted, h, door, 3667).await?;
            walk_to(owner, admitted, door, 0).await?;
            (p(32591, 32097, 14), 1, "kv.mintwallincyclops", 3028)
        }
        "minotaur-leather" => (p(32302, 32415, 7), 1, "kv.minotaurleatherquest", 5878),
        "nightmare-teddy" => {
            assert!(
                owner
                    .session_premium_gate(admitted.game_session_id)
                    .await
                    .premium_current()
            );
            super::nightmare_teddy_hunt::qualify(
                owner,
                admitted,
                "oteryn:reward-claim.kv.nightmare_teddy_quest",
            )
            .await?;
            // The teddy is above the border on this tile, at source ordinal two.
            (p(33444, 32605, 11), 2, "kv.nightmare_teddy_quest", 21982)
        }
        _ => return Err("unknown Q4 route".into()),
    };
    walk_to(owner, admitted, chest, 1).await?;
    reward(owner, admitted, chest, ordinal).await?;
    reload_reward(
        owner,
        admitted,
        h,
        &format!("oteryn:reward-claim.{claim}"),
        &format!("oteryn:item.tibia.i{item}"),
    )
    .await
}

pub(super) async fn reload_reward(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    claim: &str,
    item: &str,
) -> TestResult {
    let fence = admitted.item_fence.ok_or("reward fence")?;
    let bag = owner
        .root
        .read_character_backpack(owner.character, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("reloaded backpack")?;
    let rewards: Vec<_> = bag
        .entries
        .iter()
        .map(|entry| &entry.item)
        .filter(|entry| entry.definition.production_key == item)
        .collect();
    assert_eq!(rewards.len(), 1, "{claim}");
    assert_eq!(rewards[0].quantity, 1);
    let receipts: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(item_instance_id) FROM game_reward_claim_mint_receipts
         WHERE character_id=encode($1,'hex')::uuid AND claim_production_key=$2 LIMIT 2",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(claim)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(receipts, vec![rewards[0].item_instance_id.to_vec()]);
    Ok(())
}
