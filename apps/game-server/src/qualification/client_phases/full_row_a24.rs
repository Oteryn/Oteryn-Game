//! A24: doors, keys, tools and travel show the words and effects of Crystal. Select with rows=330:1.
//! OTERYN_A24_BATCH selects 0 (default), 1 or 2 for portals and terrain variants.
//! Part 1 selects the additional client cases in batches 0 through 6. See a24_steps.tsv for the audit index.
use super::*;
use full_row_a17::Steps;

#[path = "full_row_a24_more.rs"]
mod more;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A24");
    match std::env::var("OTERYN_E2E_ROW_PART").as_deref() {
        Ok("0") | Err(std::env::VarError::NotPresent) => {
            Box::pin(journey(&mut steps, clients)).await
        }
        Ok("1") => Box::pin(more::journey(&mut steps, clients)).await,
        value => {
            steps
                .check("part", 1, async {
                    Err::<(), _>(
                        format!("A24 expected OTERYN_E2E_ROW_PART=0 or 1, saw {value:?}").into(),
                    )
                })
                .await;
        }
    }
    steps.finish("a24");
}

use full_row_m08::Object;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseIntent, UseTarget, encode_item_use_intent,
};
use seen::{Cue, Seen};

const ROW: &str = "A24.full";
const KIT: &[(u32, u32)] = &[
    (3003, 1),
    (3308, 1),
    (3453, 1),
    (3456, 1),
    (3457, 1),
    (3483, 1),
];

#[derive(Clone, Copy, Debug)]
enum Action {
    Refuse(&'static str),
    Door(u16, bool),
    Key(bool),
    Tool(u32, u16, u32),
    Up(u32),
    Down,
    Field,
    Pressure,
    Citizen(u16, u32, &'static str),
    Portal(TilePos, TilePos),
}
use Action::*;

type Case = (&'static str, u16, Action);
const fn pos(x: u16, y: u16, z: i8) -> TilePos {
    TilePos { x, y, floor: -z }
}

// Crystal data/scripts/actions/doors, data/libs/tables/doors.lua,
// data-global/scripts/lib/register_actions.lua and actions/other/fishing.lua.
const QUEST_DOORS: &[(u16, u16)] = &[
    (1642, 1643),
    (1644, 1645),
    (1660, 1661),
    (1662, 1663),
    (1674, 1675),
    (1676, 1677),
    (1689, 1690),
    (1698, 1699),
    (5104, 5105),
    (5113, 5114),
    (5122, 5123),
    (5131, 5132),
    (5287, 5288),
    (5289, 5290),
    (5745, 5746),
    (5749, 5748),
    (6201, 6202),
    (6203, 6204),
    (6258, 6259),
    (6260, 6261),
    (6898, 6899),
    (6907, 6908),
    (7040, 7041),
    (7049, 7050),
    (7721, 7722),
    (7723, 7724),
    (8259, 8260),
    (8261, 8262),
    (8361, 8362),
    (8363, 8364),
    (9361, 9362),
    (9363, 9364),
    (9558, 9559),
    (9567, 9568),
    (9865, 9866),
    (9874, 9875),
    (11148, 11149),
    (11239, 11240),
    (11248, 11249),
    (17567, 17568),
    (17576, 17577),
    (17707, 17708),
    (17716, 17717),
    (18000, 18001),
    (18009, 18010),
    (20450, 20451),
    (20459, 20460),
    (22506, 22507),
    (22508, 22509),
    (28658, 28885),
    (28659, 28886),
    (30041, 30042),
    (30043, 30044),
    (30045, 30046),
    (30047, 30048),
    (31568, 31569),
    (31570, 31571),
    (36547, 36548),
    (39351, 39353),
    (39352, 39354),
    (42744, 42745),
    (51285, 51286),
    (51287, 51288),
];
const CASES: &[Case] = &[
    ("level-denied", 1646, Refuse("Only the worthy may pass.")),
    (
        "quest-denied",
        1642,
        Refuse("The door seems to be sealed against unwanted intruders."),
    ),
    ("locked", 1628, Refuse("It is locked.")),
    ("wrong-key", 1628, Key(false)),
    ("matching-key", 1628, Key(true)),
    ("custom-open", 1638, Door(1639, false)),
    ("custom-close", 1638, Door(1639, false)),
    ("unlocked-open", 1629, Door(1630, false)),
    ("unlocked-close", 1629, Door(1630, false)),
    ("ladder", 1948, Up(0)),
    ("rope-hint", 7762, Up(3003)),
    ("shovel", 593, Down),
    ("pick-ice", 7200, Tool(3456, 7236, 10)),
    ("pick-hole", 606, Tool(3456, 615, 10)),
    ("grass", 3696, Tool(3308, 3695, 0)),
    ("wild-growth", 2130, Tool(3308, 0, 3)),
    ("wheat", 3653, Tool(3453, 3651, 0)),
    ("fishing", 4597, Tool(3483, 4597, 2)),
    ("fire", 2131, Field),
    ("poison", 2134, Field),
    ("energy", 2135, Field),
    ("pressure", 419, Pressure),
    (
        "carlin",
        0,
        Citizen(9056, 6, "You are now a citizen of Carlin."),
    ),
    (
        "svargrond",
        0,
        Citizen(
            9066,
            16,
            "You first need to absolve the Barbarian Test Quest to become citizen!",
        ),
    ),
    ("quest-pass", 0, Door(0, true)),
    ("level-pass", 1646, Door(1647, true)),
    // Crystal data-global/startup/tables/teleport.lua, movements/others/teleport.lua
    (
        "portal-38001",
        1949,
        Portal(pos(32208, 32433, 10), pos(32167, 32438, 9)),
    ),
    (
        "portal-38003",
        1949,
        Portal(pos(32675, 31646, 10), pos(32725, 31589, 12)),
    ),
    (
        "portal-38005",
        1949,
        Portal(pos(32794, 31576, 5), pos(32812, 31577, 5)),
    ),
    (
        "portal-38010",
        1949,
        Portal(pos(32187, 31622, 8), pos(32107, 31567, 9)),
    ),
    (
        "portal-38012",
        1949,
        Portal(pos(32874, 31941, 12), pos(32874, 31948, 11)),
    ),
    (
        "portal-38014",
        1949,
        Portal(pos(32262, 31889, 10), pos(32259, 31892, 10)),
    ),
    (
        "portal-38015",
        1949,
        Portal(pos(32266, 31857, 12), pos(32266, 31864, 12)),
    ),
    (
        "portal-38017",
        1949,
        Portal(pos(33236, 31655, 13), pos(33213, 31671, 13)),
    ),
    (
        "portal-38018",
        1949,
        Portal(pos(32476, 31904, 5), pos(32476, 31904, 6)),
    ),
    (
        "portal-38019",
        1949,
        Portal(pos(32481, 31904, 4), pos(32481, 31905, 5)),
    ),
    (
        "portal-38002",
        1949,
        Portal(pos(32234, 32502, 10), pos(32167, 32438, 9)),
    ),
    (
        "portal-38004",
        1949,
        Portal(pos(32669, 31653, 10), pos(32679, 31673, 10)),
    ),
    (
        "portal-38006",
        1949,
        Portal(pos(32812, 31576, 5), pos(32794, 31577, 5)),
    ),
    (
        "portal-38011",
        1949,
        Portal(pos(32107, 31566, 9), pos(32189, 31625, 4)),
    ),
    (
        "portal-38013",
        1949,
        Portal(pos(32874, 31955, 11), pos(32874, 31942, 12)),
    ),
    (
        "portal-38016",
        1949,
        Portal(pos(32266, 31863, 12), pos(32266, 31858, 12)),
    ),
    (
        "portal-38020",
        1949,
        Portal(pos(32476, 31904, 3), pos(32476, 31904, 4)),
    ),
    (
        "portal-38021",
        1949,
        Portal(pos(32479, 31904, 2), pos(32479, 31904, 3)),
    ),
    (
        "portal-38022",
        1949,
        Portal(pos(32481, 31905, 1), pos(32480, 31905, 2)),
    ),
    ("pick-593", 593, Tool(3456, 594, 10)),
    ("pick-608", 608, Tool(3456, 609, 10)),
    ("pick-867", 867, Tool(3456, 868, 10)),
    ("pick-21341", 21341, Tool(3456, 21342, 10)),
    ("growth-3635", 3635, Tool(3308, 0, 3)),
    ("growth-30224", 30224, Tool(3308, 0, 3)),
    ("fire-2132", 2132, Field),
];

#[derive(Clone, Copy)]
struct Site {
    object: Object,
    stand: TilePos,
    action: u16,
}

fn public_stand(world: &BundleWorld, at: TilePos) -> Option<TilePos> {
    character_prep::nearby_start(world, at, |p| {
        p.x.abs_diff(at.x) + p.y.abs_diff(at.y) == 1
            && full_row_a19::plain(world, p)
            && world.facts().house_id(p).is_none()
            && world
                .base()
                .tile(p.x, p.y, p.floor)
                .is_some_and(|t| !t.no_logout())
    })
}

fn sites(world: &BundleWorld, bytes: &[u8]) -> TestResult<Vec<Option<Site>>> {
    let mut relevant = vec![false; 65536];
    for &(_, id, _) in CASES {
        relevant[usize::from(id)] = true;
    }
    let mut found = vec![None; CASES.len()];
    let mut shovel_site = None;
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        for tile in sector.tiles {
            let at = TilePos {
                x: tile.x,
                y: tile.y,
                floor: sector.floor,
            };
            for (ordinal, item) in tile.items.iter().filter(|i| i.depth == 0).enumerate() {
                let Some(appearance) =
                    crate::map::palette_appearance(&manifest.palette[item.palette as usize].key)
                else {
                    continue;
                };
                let Ok(ordinal) = u8::try_from(ordinal) else {
                    continue;
                };
                let action = item.attrs.action.unwrap_or_default();
                if !relevant[usize::from(appearance)]
                    && action != 10137
                    && !matches!(item.attrs.unique, Some(9056 | 9066))
                {
                    continue;
                }
                for (slot, &(_, id, kind)) in found.iter_mut().zip(CASES) {
                    if slot.is_some() || (id != 0 && id != appearance) {
                        continue;
                    }
                    let matches = match kind {
                        Portal(source, _) => source == at,
                        Door(0, true) => {
                            action == 10137 && QUEST_DOORS.iter().any(|pair| pair.0 == appearance)
                        }
                        Citizen(uid, ..) => item.attrs.unique == Some(uid),
                        Pressure => action > 1001,
                        Tool(3456, 594, _) => shovel_site != Some(at),
                        Up(_) => world.enterable(TilePos {
                            floor: at.floor + 1,
                            y: at.y.saturating_add(1),
                            ..at
                        }),
                        Down => world.enterable(TilePos {
                            floor: at.floor - 1,
                            ..at
                        }),
                        _ => match id {
                            1646 => (1002..=1100).contains(&action),
                            1642 => action > 0,
                            1628 => (1..u16::MAX).contains(&action),
                            1629 => !matches!(action, 101 | 1001),
                            _ => true,
                        },
                    };
                    if !matches || world.facts().house_id(at).is_some() {
                        continue;
                    }
                    let object = Object {
                        at,
                        ordinal,
                        appearance,
                    };
                    if let Some(stand) = public_stand(world, at) {
                        if matches!(kind, Down) {
                            shovel_site = Some(at);
                        }
                        *slot = Some(Site {
                            object,
                            stand,
                            action,
                        });
                    }
                }
            }
        }
        Ok(())
    })?;
    Ok(found)
}

async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let own = character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_P02_ACCOUNT")]);
    let Some((accounts, characters)) = steps.check("character", 30, own).await else {
        return;
    };
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::declare_seeded(
        ROW,
        "tools, numbered keys, White Raven door storage, level 100 knight and adjacent starts",
        "exercise the authored objects and arrival tiles directly",
    );
    steps
        .check("first-login", 45, async {
            let mut client = connect_world(clients, 0xa4).await?;
            let mut seen = Seen::default();
            let result = seen
                .require(
                    &mut client,
                    Duration::from_secs(2),
                    &[Cue::Text("Please choose your outfit.".into())],
                )
                .await;
            harness_support::seed_logout(&mut client).await?;
            result
        })
        .await;
    steps
        .check("tools", 45, async {
            let mut client = connect_world(clients, 0xa4).await?;
            let result = character_prep::grant_items(&client, KIT).await;
            harness_support::seed_logout(&mut client).await?;
            result
        })
        .await;
    let Some((world, found, batch)) = steps
        .check("map", 90, async {
            let batch = std::env::var("OTERYN_A24_BATCH")
                .unwrap_or_else(|_| "0".to_owned())
                .parse::<u8>()?;
            full_row_a17::require(
                batch <= 2,
                ("OTERYN_A24_BATCH expected 0, 1 or 2, saw", batch),
            )?;
            let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
            let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
            let world = load_world(
                bytes.clone(),
                &pin,
                WorldId::decode(&clients.world)?,
                ChannelId::decode(&clients.channel)?,
            )?;
            Ok((world, sites(world, &bytes)?, batch))
        })
        .await
    else {
        return;
    };
    // Run the core cases every time. Rotate repeated destinations and terrain variants.
    let mut rotation = 0usize;
    for (&(name, id, kind), site) in CASES.iter().zip(found) {
        if matches!(kind, Portal(..))
            || name.starts_with("growth-")
            || name == "fire-2132"
            || matches!(name, "pick-593" | "pick-608" | "pick-867" | "pick-21341")
        {
            let selected = rotation % 3 == usize::from(batch);
            rotation += 1;
            if !selected {
                continue;
            }
        }
        steps
            .check(name, 34, async {
                let site = site.ok_or_else(|| {
                    format!("{name}: expected accessible {id} {kind:?}, saw none")
                })?;
                if let Key(right) = kind {
                    let mut seed = connect_world(clients, 0xa4).await?;
                    let (key, number) = if right {
                        (2968, site.action)
                    } else {
                        (2967, site.action + 1)
                    };
                    character_prep::seed_numbered_key(clients, 1, &mut seed, key, number).await?;
                }
                if let Door(0, true) = kind {
                    character_prep::seed_quest_track(
                        clients,
                        1,
                        "oteryn:quest.the_white_raven_monastery_quest",
                        "oteryn:quest-progress/quest/u7_24/the_white_raven_monastery/door",
                        1,
                    )
                    .await?;
                } else if let Door(_, true) = kind {
                    character_prep::prepare_build(clients, 1, 100, "knight").await?;
                }
                character_prep::place_released_character(clients, 1, ROW, site.stand, name).await?;
                let mut client = connect_world(clients, 0xa4).await?;
                let result = exercise(&mut client, world, site, name, kind).await;
                let logout = harness_support::seed_logout(&mut client).await;
                result.map_err(|e| format!("{name} {:?} expected {kind:?}: {e}", site.object))?;
                logout
            })
            .await;
    }
}

fn pose(client: &mut DevClientSession, object: Object) -> Option<(u64, u16)> {
    client
        .session_mut()
        .world_map_snapshot()
        .into_iter()
        .flat_map(|map| map.tiles)
        .filter(|cell| tile(cell.position).ok() == Some(object.at))
        .flat_map(|cell| cell.items)
        .find_map(|item| match item.origin {
            oteryn_protocol_oteryn::world_map::MapOrigin::BaseOrdinal {
                ordinal,
                object_revision,
            } if ordinal == object.ordinal => Some((object_revision, item.appearance_id)),
            _ => None,
        })
}

async fn use_once(
    client: &mut DevClientSession,
    world: &BundleWorld,
    object: Object,
    tool: u32,
    seen: &mut Seen,
) -> TestResult<String> {
    let (revision, _) = pose(client, object)
        .ok_or_else(|| format!("expected {object:?} in view, saw no placement"))?;
    let target = full_row_m08::target(world, object, revision)?;
    let (target, use_with_map_item) = if tool == 0 {
        (UseTarget::WorldObject(target), None)
    } else {
        (
            UseTarget::Item(full_row_w19b::handle(client, tool)?),
            Some(MapUseTarget::Object(target)),
        )
    };
    let payload = encode_item_use_intent(&UseIntent {
        target,
        use_with: None,
        use_with_map_item,
        use_with_position: None,
    })
    .map_err(|e| format!("use intent {e:?}"))?;
    let answer = character_prep::use_payload_unless_busy(client, &payload).await?;
    if let Ok((_, Some(detail))) =
        oteryn_protocol_oteryn::refusal_detail::split_refusal_detail(&answer.payload)
    {
        seen.answered(detail.reference_message());
    }
    Ok(format!(
        "{:?} {:?}",
        answer.status,
        crate::qualification::decode_use_reply(&answer.payload)
    ))
}

async fn exercise(
    client: &mut DevClientSession,
    world: &BundleWorld,
    site: Site,
    name: &str,
    kind: Action,
) -> TestResult {
    let Site { object, stand, .. } = site;
    let at = object.at;
    let basis = spatial_basis::current(client)?;
    let here = tile(client.world_spatial().actor_position)?;
    full_row_a17::require(here == stand, (name, "expected start", stand, "seen", here))?;
    let closing = name.ends_with("-close");
    let mut destination = stand;
    let mut appearance = None;
    let mut cues = Vec::new();
    let mut tool = 0;
    let mut walk_in = false;
    let effect = |p, id| Cue::EffectAt(basis.position(p), id);
    match kind {
        Refuse(words) => {
            cues.push(if object.appearance == 1628 {
                Cue::Text(words.into())
            } else {
                Cue::TextAs("advance".into(), words.into())
            });
            appearance = Some(Some(object.appearance));
        }
        Door(open, pass) => {
            let open = if open == 0 {
                QUEST_DOORS
                    .iter()
                    .find(|pair| pair.0 == object.appearance)
                    .ok_or("expected Crystal quest door pair, none found")?
                    .1
            } else {
                open
            };
            if closing && pose(client, object).map(|p| p.1) == Some(object.appearance) {
                let mut setup = Seen::start(client);
                let reply = use_once(client, world, object, 0, &mut setup).await?;
                setup.watch(client, Duration::from_millis(400)).await?;
                let got = pose(client, object);
                full_row_a17::require(
                    got.map(|p| p.1) == Some(open),
                    (name, "expected open", open, "seen", got, reply, setup),
                )?;
            }
            if pass {
                destination = at;
            }
            cues.push(Cue::Sound(if closing { 2675 } else { 2674 }));
            appearance = Some(Some(if closing { object.appearance } else { open }));
        }
        Key(right) => {
            tool = if right { 2968 } else { 2967 };
            cues.push(if right {
                Cue::Sound(2674)
            } else {
                Cue::Text("The key does not match.".into())
            });
            appearance = Some(Some(if right { 1630 } else { 1628 }));
        }
        Tool(id, after, magic) => {
            tool = id;
            appearance = Some((after != 0).then_some(after));
            if magic != 0 {
                cues.push(effect(at, magic));
            }
        }
        Up(id) => {
            tool = id;
            destination = TilePos {
                floor: at.floor + 1,
                y: at.y + 1,
                ..at
            };
            if id != 0 {
                cues.push(Cue::TextAs("advance".into(),"You have successfully used your rope to climb out of the hole. Congratulations! Now continue to the east.".into()));
            }
        }
        Down => {
            tool = 3457;
            destination = TilePos {
                floor: at.floor - 1,
                ..at
            };
        }
        Field => {
            walk_in = true;
            destination = at;
            cues.push(effect(at, 3));
        }
        Pressure => {
            walk_in = true;
            cues.push(effect(at, 13));
            cues.push(Cue::Text(
                "The tile seems to be protected against unwanted intruders.".into(),
            ));
        }
        Citizen(_, town, words) => {
            walk_in = true;
            let temple = world
                .base()
                .subareas
                .town(town)
                .and_then(|area| area.temple)
                .ok_or_else(|| format!("expected town {town} temple, saw none"))?;
            destination = TilePos {
                x: temple.x,
                y: temple.y,
                floor: temple.floor,
            };
            cues.push(effect(destination, 11));
            cues.push(if town == 6 {
                Cue::TextAs("advance".into(), words.into())
            } else {
                Cue::Text(words.into())
            });
        }
        Portal(_, to) => {
            walk_in = true;
            destination = to;
            cues.push(effect(to, 11));
        }
    }
    client.service_liveness(Duration::from_millis(200)).await?;
    let mut seen = Seen::start(client);
    let answer = if walk_in {
        let direction = if stand.x < at.x {
            StepDirection::East
        } else if stand.x > at.x {
            StepDirection::West
        } else if stand.y < at.y {
            StepDirection::South
        } else {
            StepDirection::North
        };
        format!("{:?}", client.step(direction).await?)
    } else {
        use_once(client, world, object, tool, &mut seen).await?
    };
    seen.watch(client, Duration::from_millis(600)).await?;
    let required = seen.require(client, Duration::from_secs(2), &cues).await;
    let landed = tile(client.world_spatial().actor_position)?;
    let shown = pose(client, object).map(|p| p.1);
    let misplaced_sound = matches!(kind, Door(..))
        && !seen
            .sounds
            .contains(&(basis.position(at), if closing { 2675 } else { 2674 }));
    if misplaced_sound
        || required.is_err()
        || landed != destination
        || appearance.is_some_and(|a| a != shown)
    {
        return Err(format!("{name} expected position={destination:?} object={at:?} appearance={appearance:?} cues={cues:?}, saw position={landed:?} appearance={shown:?} answer={answer} events={seen:?} result={required:?}").into());
    }
    Ok(())
}
