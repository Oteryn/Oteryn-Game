//! A01: A qualified player enters a level doorway, then earns access to Jimmy’s door.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::world_object::UseDisposition;

const ROW: &str = "A01.full";
const STEP: &str = "qualified-level-door";
const QUEST_STEP: &str = "earned-quest-door";

struct LevelDoor {
    at: TilePos,
    ordinal: u8,
    closed: u16,
    open: u16,
    level: u32,
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    character_prep::indexed_with_position_restore(ROW, clients, 1, async |fixture| {
        let started = std::time::Instant::now();
        let result = verdict::observe(journey(clients, fixture)).await;
        let (status, detail) = match result {
            Ok(()) => ("PASS", format!("{STEP},{QUEST_STEP}")),
            Err(error) => (
                "FAIL",
                error
                    .to_string()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join("-"),
            ),
        };
        evidence(&format!(
            "e2e_all scenario={ROW} status={status} seconds={:.3} evidence={detail}",
            started.elapsed().as_secs_f64(),
        ));
    })
    .await;
}

const DOOR_POSES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../content/movement/doors.json"
));

#[derive(serde::Deserialize)]
struct DoorPoses {
    level_doors: Vec<(u16, u16)>,
    quest_doors: Vec<(u16, u16)>,
}

fn level_doors(bytes: &[u8]) -> TestResult<Vec<LevelDoor>> {
    let poses: DoorPoses = serde_json::from_str(DOOR_POSES)?;
    let mut doors = Vec::new();
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        for tile in sector.tiles {
            for (ordinal, item) in tile.items.iter().filter(|item| item.depth == 0).enumerate() {
                let appearance =
                    crate::map::palette_appearance(&manifest.palette[item.palette as usize].key);
                let Some(&(closed, open)) = poses
                    .level_doors
                    .iter()
                    .find(|(closed, _)| Some(*closed) == appearance)
                else {
                    continue;
                };
                // A placed level door stores the minimum level as action ID minus 1000.
                let Some(level) = item
                    .attrs
                    .action
                    .and_then(|id| id.checked_sub(1000))
                    .filter(|level| *level > 0)
                else {
                    continue;
                };
                doors.push(LevelDoor {
                    at: TilePos {
                        x: tile.x,
                        y: tile.y,
                        floor: sector.floor,
                    },
                    ordinal: u8::try_from(ordinal).map_err(|_| {
                        oteryn_world_bundle::Error::Limit("A01 door ordinal".into())
                    })?,
                    closed,
                    open,
                    level: u32::from(level),
                });
            }
        }
        Ok(())
    })?;
    Ok(doors)
}

async fn use_level_door(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
    world: &BundleWorld,
    doors: &[LevelDoor],
) -> TestResult {
    let mut level = general_stats::query(client, 1).await?.0.level;
    if !doors.iter().any(|door| door.level <= level) {
        character_prep::declare_seeded(
            ROW,
            "level 100 explorer build",
            "the positive level-door case starts qualified without levelling during the row",
        );
        harness_support::seed_logout(client).await?;
        wait_character_released(clients, 1).await?;
        character_prep::prepare_build(clients, 1, 100, "explorer").await?;
        *client = connect_world(clients, 0xa3).await?;
        level = general_stats::query(client, 1).await?.0.level;
        if level != 100 {
            return Err(format!("A01 provisioned level 100, admitted at {level}").into());
        }
    }
    let from = tile(client.world_spatial().actor_position)?;
    let mut qualified: Vec<_> = doors.iter().filter(|door| door.level <= level).collect();
    // The step ends with a logout in the doorway, so a door in a no-logout zone comes last.
    let no_logout = |at: TilePos| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_none_or(|tile| tile.no_logout())
    };
    qualified.sort_by_key(|door| {
        (
            no_logout(door.at),
            door.at.floor.abs_diff(from.floor),
            door.at.x.abs_diff(from.x).max(door.at.y.abs_diff(from.y)),
        )
    });
    let (door, start) = qualified.into_iter().find_map(|door| {
        character_prep::interaction_start(world, door.at, 1).map(|start| (door, start))
    }).ok_or_else(|| format!("step={STEP} no authored level door with a walkable approach at player level {level}"))?;
    let beside = |at: TilePos| {
        at.floor == door.at.floor && at.x.abs_diff(door.at.x).max(at.y.abs_diff(door.at.y)) == 1
    };
    let path = match route(world, from, beside).filter(|path| path.len() <= 35) {
        Some(path) => path,
        None => {
            fixture.relocate(clients, client, start, STEP).await?;
            route(world, start, beside).ok_or("A01 no route from fixture start to doorway")?
        }
    };
    walk(client, world, &path).await?;
    client_row_m05::expect_map_pose(client, door.at, door.ordinal, door.closed, 0).await?;
    open_and_enter(client, world, door.at, door.ordinal, door.open).await
}

/// The wrong lanes in content/quests/authored-bindings/top_of_the_city_quest.json. One step on
/// them loses the pursuit, and a shortest diagonal path between two correct lanes can cross one.
fn loses_pursuit(at: TilePos) -> bool {
    matches!(
        (at.x, at.y, at.floor),
        (32832..=32836, 31314, -6)
            | (32826, 31322..=31325, -6)
            | (32821, 31345..=31346, -5)
            | (32822, 31351..=31352, -5)
            | (32825..=32830, 31362, -5)
            | (32835, 31360..=31361, -5)
            | (32836..=32839, 31356, -5)
            | (32844, 31359..=31360, -5)
            | (32847..=32850, 31362 | 31364, -5)
    )
}

/// Health potions for the roofs: their Assassins hunt everyone who walks there.
const STRONG_HEALTH_POTION: u32 = 236;

/// Drinks when half of the health is gone.
async fn drink(client: &mut DevClientSession) -> TestResult {
    let vitals = *client.actor_vitals().ok_or("A01 vitals missing")?;
    if vitals.health == 0 {
        return Err("A01 the character died on the roofs".into());
    }
    if vitals.health * 2 > vitals.max_health {
        return Ok(());
    }
    let potion = provisioning::item_reference(&provisioning::item_index()?, STRONG_HEALTH_POTION)?;
    let handle = client
        .inventory()
        .and_then(|bag| {
            bag.entries
                .iter()
                .find(|entry| entry.item_definition_ref == potion)
        })
        .map(|entry| entry.handle)
        .ok_or("A01 no health potion left")?;
    let reply = client.use_item(handle).await?;
    evidence(&format!(
        "A01_DRINK health={} disposition={:?}",
        vitals.health, reply.disposition
    ));
    Ok(())
}

/// Fights whatever shows itself next to the character for a few seconds and drinks when hurt.
async fn stand_ground(client: &mut DevClientSession) -> TestResult {
    use oteryn_dev_client::EntityKind;
    let until = tokio::time::Instant::now() + Duration::from_secs(4);
    let mut target = None;
    while tokio::time::Instant::now() < until {
        drink(client).await?;
        let here = tile(client.world_spatial().actor_position)?;
        let near = client.world_entities().and_then(|entities| {
            entities
                .iter()
                .filter(|entry| entry.kind == EntityKind::Creature)
                .find(|entry| {
                    tile(entry.position).is_ok_and(|at| {
                        at.floor == here.floor
                            && at.x.abs_diff(here.x).max(at.y.abs_diff(here.y)) == 1
                    })
                })
                .map(|entry| entry.entity)
        });
        if let Some(entity) = near
            && target != near
        {
            client.session_mut().attack_target(Some(&entity)).await?;
        }
        target = near;
        client.service_liveness(Duration::from_millis(250)).await?;
    }
    Ok(())
}

async fn walk_to(client: &mut DevClientSession, world: &BundleWorld, at: TilePos) -> TestResult {
    let mut hidden = 0;
    loop {
        drink(client).await?;
        let from = tile(client.world_spatial().actor_position)?;
        let path = route_avoiding(world, from, |tile| tile == at, |tile| !loses_pursuit(tile))
            .ok_or_else(|| format!("A01 no route from {from:?} to {at:?}"))?;
        // A detour around a visible creature keeps off the wrong lanes too.
        let walked = walk_with_landings(client, &path, |at, direction| {
            destination(world, at, direction).filter(|&next| !loses_pursuit(next))
        });
        match walked.await {
            // An Assassin of the roofs that turned invisible holds the way unseen for a while;
            // once it shows again, the walk fights it.
            Err(error) if hidden < 8 && error.to_string().contains("disposition: Blocked") => {
                hidden += 1;
                evidence(&format!("A01_WALK hidden_blocker={hidden} at={from:?}"));
                stand_ground(client).await?;
            }
            walked => return walked,
        }
    }
}

fn placement(world: &BundleWorld, at: TilePos, ordinal: u8) -> TestResult<Vec<u8>> {
    let key = crate::map::view::placement_key(at, ordinal).ok_or("A01 object placement")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(placement)
}

async fn open_and_enter(
    client: &mut DevClientSession,
    world: &BundleWorld,
    at: TilePos,
    ordinal: u8,
    open: u16,
) -> TestResult {
    let reply = client
        .use_object(&placement(world, at, ordinal)?, 0)
        .await?;
    if reply.disposition != UseDisposition::Committed {
        return Err(format!("door {at:?} opening reply={reply:?}").into());
    }
    // Native level and quest door USE enters the doorway and advances its pose once.
    client_row_m05::expect_map_pose(client, at, ordinal, open, 1).await?;
    character_prep::await_state(client, "position in the opened doorway", |client, _| {
        (tile(client.world_spatial().actor_position).ok() == Some(at)).then_some(())
    })
    .await
}

async fn quest_door(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
    world: &BundleWorld,
    bytes: &[u8],
) -> TestResult {
    use oteryn_gameplay_quests::quest::top_of_the_city::JIMMY_DOOR;
    use oteryn_protocol_oteryn::world_map::MapOrigin;

    let compiled = oteryn_world_bundle::bundle::visit(bytes, |_, _| Ok(()))?;
    let iriana = compiled
        .npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.iriana")
        .ok_or("authored Iriana missing")?;
    // The pinned roof route in city_route.rs starts on the walkable tile north of Iriana.
    let site = |x, y, floor| TilePos { x, y, floor };
    character_prep::declare_seeded(
        ROW,
        "100 strong health potions",
        "the quest door is the check, not the shopping before the roofs",
    );
    character_prep::grant_item(client, STRONG_HEALTH_POTION, 100).await?;
    fixture
        .relocate(
            clients,
            client,
            site(32849, 31299, -7),
            "Iriana's authored approach",
        )
        .await?;
    let iriana = npc_lookup::live_npc(client, world, iriana).await?;
    for text in ["hi", "quest"] {
        let lines = full_row_a15::ask(client, iriana, text).await?;
        evidence(&format!("A01_TALK said={text:?} heard={lines:?}"));
    }

    // Follow the correct bridge lanes from the published quest route. Visiting the wrong lane
    // loses the pursuit, and the door must still enforce that consequence.
    walk_to(client, world, site(32845, 31300, -7)).await?;
    harness_support::route_step_expected(client, StepDirection::East, site(32846, 31299, -6))
        .await?;
    for (x, y) in [
        (32837, 31315),
        (32834, 31315),
        (32827, 31324),
        (32834, 31331),
    ] {
        walk_to(client, world, site(x, y, -6)).await?;
    }
    let ladder = site(32833, 31331, -6);
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("roof ladder map missing")?;
    let (ordinal, revision) = map
        .tiles
        .iter()
        .find(|entry| tile(entry.position).ok() == Some(ladder))
        .and_then(|entry| {
            entry.items.iter().find_map(|item| match item.origin {
                MapOrigin::BaseOrdinal {
                    ordinal,
                    object_revision,
                } if crate::map::floor::is_ladder_appearance(item.appearance_id) => {
                    Some((ordinal, object_revision))
                }
                _ => None,
            })
        })
        .ok_or("east roof ladder is not visible")?;
    let reply = client
        .use_object(&placement(world, ladder, ordinal)?, revision)
        .await?;
    if reply.disposition != UseDisposition::Committed {
        return Err(format!("east roof ladder refused: {reply:?}").into());
    }
    character_prep::await_state(client, "roof ladder landing", |client, _| {
        (tile(client.world_spatial().actor_position).ok() == Some(site(32833, 31332, -5)))
            .then_some(())
    })
    .await?;
    for (x, y) in [
        (32820, 31346),
        (32823, 31351),
        (32827, 31363),
        (32834, 31360),
        (32837, 31355),
        (32843, 31359),
        (32849, 31363),
        (32856, 31362),
    ] {
        walk_to(client, world, site(x, y, -5)).await?;
    }
    harness_support::route_step_expected(client, StepDirection::South, site(32856, 31363, -6))
        .await?;
    walk_to(client, world, site(32858, 31373, -6)).await?;

    let at = site(JIMMY_DOOR.x, JIMMY_DOOR.y, JIMMY_DOOR.floor);
    let mut door = None;
    let poses: DoorPoses = serde_json::from_str(DOOR_POSES)?;
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        if sector.floor == at.floor
            && let Some(tile) = sector
                .tiles
                .iter()
                .find(|tile| tile.x == at.x && tile.y == at.y)
        {
            for (ordinal, item) in tile.items.iter().filter(|item| item.depth == 0).enumerate() {
                let appearance =
                    crate::map::palette_appearance(&manifest.palette[item.palette as usize].key);
                if let Some(&(closed, open)) = poses
                    .quest_doors
                    .iter()
                    .find(|(closed, _)| Some(*closed) == appearance)
                {
                    door = Some((
                        u8::try_from(ordinal).map_err(|_| {
                            oteryn_world_bundle::Error::Limit("Jimmy door ordinal".into())
                        })?,
                        closed,
                        open,
                    ));
                }
            }
        }
        Ok(())
    })?;
    let (ordinal, closed, open) = door.ok_or("authored Jimmy quest door missing")?;
    client_row_m05::expect_map_pose(client, at, ordinal, closed, 0).await?;
    let entered = open_and_enter(client, world, at, ordinal, open).await;
    if entered.is_err() {
        // Names the lane the pursuit was lost on; the check above keeps its own verdict.
        let read = async {
            let mut db = sqlx::PgConnection::connect(clients.url).await?;
            sqlx::query_as::<_, (String, i64)>(
                "SELECT track_key,value FROM game_character_quest_tracks
                 WHERE character_id=encode($1,'hex')::uuid
                   AND track_key LIKE '%top-of-the-city%' ORDER BY track_key LIMIT 8",
            )
            .bind(clients.characters[1].as_slice())
            .fetch_all(&mut db)
            .await
        };
        let tracks = within_fixture_database("A01 quest tracks", read).await?;
        evidence(&format!("A01_TRACKS {tracks:?}"));
    }
    entered
}

async fn journey(
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut failures = Vec::new();
    for name in [STEP, QUEST_STEP] {
        let result = verdict::indexed_timeout(Duration::from_secs(300), async {
            let mut client = connect_world(clients, if name == STEP { 0xa1 } else { 0xa2 }).await?;
            let check = if name == STEP {
                match level_doors(&bytes) {
                    Ok(doors) => use_level_door(&mut client, clients, fixture, world, &doors).await,
                    Err(error) => Err(error),
                }
            } else {
                quest_door(&mut client, clients, fixture, world, &bytes).await
            };
            let logout = if name == STEP {
                harness_support::seed_logout(&mut client).await
            } else {
                // The roofs' Assassins leave the character in a fight.
                full_row_p05::logout_after_combat(&mut client).await
            };
            if let Err(error) = &logout {
                evidence(&format!(
                    "A01_CHECK step={name}-logout FAIL observed={error}"
                ));
            }
            check.and(logout)
        })
        .await
        .unwrap_or_else(|_| Err("step exceeded 300s".into()));
        match result {
            Ok(()) => evidence(&format!("A01_CHECK step={name} PASS")),
            Err(error) => {
                evidence(&format!("A01_CHECK step={name} FAIL observed={error}"));
                failures.push(format!("{name}:{error}"));
            }
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join(" | ").into())
    }
}
