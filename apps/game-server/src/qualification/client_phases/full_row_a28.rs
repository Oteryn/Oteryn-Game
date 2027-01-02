//! A28. World observations against Crystal 201189f8.
use super::*;
use full_row_a17::{Steps, require};
use full_row_e09 as mail;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{
    CommandStatus,
    depot::{self, DepotAction, DepotIntent, DepotOutcome},
    item_view::ItemMoveOutcome,
    world_clock,
    world_spatial_entities::EntityDetail,
};
use seen::{Cue, Seen};
use std::time::Instant;

#[path = "full_row_a28_more.rs"]
mod more;

const GAP: Duration = Duration::from_millis(200);

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A28");
    match std::env::var("OTERYN_E2E_ROW_PART") {
        Err(std::env::VarError::NotPresent) => Box::pin(journey(&mut steps, clients)).await,
        Ok(part) if part == "0" => Box::pin(journey(&mut steps, clients)).await,
        Ok(part) if part == "1" => Box::pin(more::run(&mut steps, clients)).await,
        value => {
            steps
                .check("part", 1, async {
                    require(false, ("OTERYN_E2E_ROW_PART expected 0 or 1, saw", value))
                })
                .await;
        }
    }
    steps.finish("world");
}

struct Map {
    world: &'static BundleWorld,
    portals: Vec<TilePos>,
    stairs: BTreeMap<TilePos, u8>,
}

fn read_map(clients: &SeamClients<'_>) -> TestResult<Map> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let mut portals = Vec::new();
    let mut stairs = BTreeMap::new();
    oteryn_world_bundle::bundle::visit(&bytes, |manifest, sector| {
        for t in sector.tiles {
            if t.items
                .iter()
                .any(|i| i.depth == 0 && i.attrs.teleport.is_some())
            {
                portals.push(TilePos {
                    x: t.x,
                    y: t.y,
                    floor: sector.floor,
                });
            }
            let mask = t
                .items
                .iter()
                .filter(|i| i.depth == 0)
                .filter_map(|i| {
                    crate::map::palette_appearance(&manifest.palette[i.palette as usize].key)
                })
                .fold(0, |m, id| m | flag(id));
            if mask != 0 {
                stairs.insert(
                    TilePos {
                        x: t.x,
                        y: t.y,
                        floor: sector.floor,
                    },
                    mask,
                );
            }
        }
        Ok(())
    })?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    Ok(Map {
        world,
        stairs,
        portals,
    })
}

async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some(map) = steps.check("map", 90, async { read_map(clients) }).await else {
        return;
    };
    let Some((accounts, characters)) = steps
        .check(
            "players",
            60,
            character_prep::dedicated_slots(
                clients,
                &[(0, "NODE_BOOT_P01_ACCOUNT"), (1, "NODE_BOOT_P02_ACCOUNT")],
            ),
        )
        .await
    else {
        return;
    };
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::declare_seeded(
        "A28.full",
        "two blank letters and a gold coin",
        "post twice and identify the same depot deposit across towns",
    );
    if let Some(mut sender) = steps
        .check(
            "sender",
            90,
            character_prep::connect_world_with_items(clients, 0x28, &[(3031, 1), (3505, 2)]),
        )
        .await
    {
        steps
            .check("view-horizontal", 3, async {
                view(&mut sender, map.world, true)
            })
            .await;
        steps
            .check("view-vertical", 3, async {
                view(&mut sender, map.world, false)
            })
            .await;
        steps.check("clock", 5, async { light(&mut sender) }).await;
        steps
            .check("mailbox", 80, async {
                let (at, _) = mail::mailbox(
                    map.world,
                    &provisioning::item_index()?,
                    tile(sender.world_spatial().actor_position)?,
                )?;
                approach(&mut sender, map.world, |p| full_row_a17::within(p, at, 1)).await
            })
            .await;
        if let Some(mut receiver) = steps
            .check(
                "recipient",
                45,
                full_e2ef4::keep_alive(&mut sender, connect_character(clients, 0x29, 0)),
            )
            .await
        {
            steps
                .check(
                    "recipient-depot",
                    80,
                    full_e2ef4::keep_alive(
                        &mut sender,
                        approach(&mut receiver, map.world, |p| near_locker(map.world, p)),
                    ),
                )
                .await;
            let author = player_name(&sender).map_err(|e| e.to_string());
            let mut notice = Seen::start(&mut receiver);
            steps
                .check(
                    "two-letters",
                    18,
                    letters(&mut sender, &receiver, map.world),
                )
                .await;
            steps
                .check("arrival", 4, async {
                    require(
                        near_locker(map.world, tile(receiver.world_spatial().actor_position)?),
                        (
                            "mail expected near locker",
                            receiver.world_spatial().actor_position,
                        ),
                    )?;
                    notice
                        .require(
                            &mut receiver,
                            Duration::from_secs(2),
                            &[Cue::TextAs(
                                "advance".into(),
                                "New mail has arrived.".into(),
                            )],
                        )
                        .await
                })
                .await;
            steps
                .check("stamped", 10, async {
                    let count = mail::inbox(&mail::depot_search(&mut receiver, 3506).await?);
                    require(
                        count == 2,
                        ("new recipient expected two stamped letters", count),
                    )
                })
                .await;
            steps
                .check(
                    "letter-writer",
                    10,
                    full_e2ef4::keep_alive(&mut sender, writer(&mut receiver, &author)),
                )
                .await;
            steps
                .check(
                    "recipient-out",
                    15,
                    full_e2ef4::keep_alive(
                        &mut sender,
                        harness_support::seed_logout(&mut receiver),
                    ),
                )
                .await;
        }
        steps
            .check(
                "locker",
                80,
                approach(&mut sender, map.world, |p| near_locker(map.world, p)),
            )
            .await;
        for (name, n) in [
            ("box-1", 1),
            ("box-17", 17),
            ("box-18", 18),
            ("box-19", 19),
            ("box-20", 20),
        ] {
            steps.check(name, 8, browse(&mut sender, n)).await;
        }
        steps
            .check("shared-box", 30, shared(&mut sender, map.world))
            .await;
        steps
            .check("sender-out", 15, harness_support::seed_logout(&mut sender))
            .await;
    }
    character_prep::declare_seeded(
        "A28.full",
        "eight torches and a rope",
        "crowd one tile with a recognizable rope among torches",
    );
    if let Some(mut carrier) = steps
        .check(
            "tile-items",
            60,
            character_prep::connect_world_with_items(clients, 0x2b, &[(2920, 8), (3003, 1)]),
        )
        .await
    {
        steps
            .check(
                "bare-ground",
                35,
                approach(&mut carrier, map.world, |p| {
                    map.world.base().tile(p.x, p.y, p.floor).is_some_and(|t| {
                        t.walkable() && t.depths().iter().filter(|d| **d == 0).count() == 1
                    })
                }),
            )
            .await;
        steps
            .check("down-order", 12, stack(&mut carrier, 0, 2))
            .await;
        steps
            .check("self-slot", 22, stack(&mut carrier, 2, 9))
            .await;
        steps
            .check(
                "carrier-out",
                15,
                harness_support::seed_logout(&mut carrier),
            )
            .await;
    }
    if let Some(mut walker) = steps
        .check("walker", 45, connect_character(clients, 0x2a, 0))
        .await
    {
        steps
            .check(
                "uninvited-house-door",
                45,
                uninvited(&mut walker, map.world),
            )
            .await;
        steps
            .check("house-out", 15, harness_support::seed_logout(&mut walker))
            .await;
    }
    for (name, kind) in [
        ("stairs-north", 2),
        ("stairs-south", 4),
        ("stairs-east", 8),
        ("stairs-west", 16),
        ("stairs-south-alt", 32),
        ("stairs-east-alt", 64),
        ("hole", 1),
        ("inverse-stairs", 3),
        ("missing-exit", 5),
        ("portal-west", 6),
        ("portal-east", 7),
        ("portal-chain", 9),
        ("portal-solid", 10),
        ("portal-missing", 11),
    ] {
        steps
            .check(name, 40, async {
                let stand = map
                    .stand(kind)
                    .ok_or_else(|| format!("no public approach for {name}"))?;
                character_prep::place_released_character(clients, 0, "A28", stand, name).await?;
                let mut walker = connect_character(clients, 0x2a, 0).await?;
                let result = cross(&mut walker, &map, kind).await;
                let logout = harness_support::seed_logout(&mut walker).await;
                result.and(logout)
            })
            .await;
    }
    steps
        .check("walker-out", 15, async {
            wait_character_released(clients, 0).await?;
            let mut walker = connect_character(clients, 0x2a, 0).await?;
            harness_support::seed_logout(&mut walker).await
        })
        .await;
}

async fn approach(
    client: &mut DevClientSession,
    world: &BundleWorld,
    goal: impl Fn(TilePos) -> bool,
) -> TestResult {
    let start = tile(client.world_spatial().actor_position)?;
    let path = route(world, start, &goal)
        .ok_or_else(|| format!("expected reachable approach from {start:?}, found none"))?;
    walk(client, world, &path).await?;
    let at = tile(client.world_spatial().actor_position)?;
    require(goal(at), ("expected approach tile", at))
}

// Game::start overwrites the header initializer with local minute * 24.
// Game::checkLight advances by four, entering the strict dawn/dusk windows at 356 and 1044.
fn light(client: &mut DevClientSession) -> TestResult {
    let snapshot = client
        .session_mut()
        .gated_snapshot(world_clock::STATE_DOMAIN_WORLD_CLOCK)
        .ok_or("expected login world clock, absent")?;
    let clock = world_clock::decode_world_clock(&snapshot.payload)
        .map_err(|e| format!("expected world clock, saw {e:?}"))?;
    let m = u32::from(clock.tibian_minute);
    let level = match m {
        356..=472 => 40 + 7 * (1 + (m - 356) / 4),
        473..=1043 => 250,
        1044..=1160 => 250 - 7 * (1 + (m - 1044) / 4),
        _ => 40,
    };
    require(
        m <= 1440 && m % 4 == 0 && u32::from(clock.light_level) == level,
        ("expected four-minute tick and light", level, clock),
    )
}

fn player_name(receiver: &DevClientSession) -> TestResult<String> {
    let entities = receiver
        .world_entities()
        .ok_or("expected recipient, no entities")?;
    let name = entities
        .iter()
        .find(|e| &e.entity.identity == entities.own_identity())
        .and_then(|e| e.display_name)
        .ok_or("expected recipient name, absent")?
        .as_str()
        .map_err(|e| format!("expected readable name, saw {e:?}"))?
        .to_owned();
    Ok(name)
}
async fn letters(
    sender: &mut DevClientSession,
    receiver: &DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    let name = player_name(receiver)?;
    let index = provisioning::item_index()?;
    let letter = provisioning::item_reference(&index, 3505)?;
    let from = tile(sender.world_spatial().actor_position)?;
    let (at, _) = mail::mailbox(world, &index, from)?;
    require(
        full_row_a17::within(from, at, 1),
        ("expected adjacent mailbox", at, from),
    )?;
    let handles = sender
        .inventory()
        .ok_or("expected letters, no inventory")?
        .entries
        .iter()
        .filter(|e| e.item_definition_ref == letter)
        .map(|e| e.handle)
        .collect::<Vec<_>>();
    require(handles.len() == 2, ("expected two letters", &handles))?;
    for h in &handles {
        sender.service_liveness(GAP).await?;
        mail::write(sender, h.get(), format!("{name}\nThais")).await?;
    }
    sender.service_liveness(GAP).await?;
    let mut seen = Seen::start(sender);
    let start = Instant::now();
    let first = mail::post(sender, handles[0], at).await?;
    seen.note(&sender.take_events());
    seen.watch(sender, GAP).await?;
    let remaining = character_prep::await_state(sender, "one unposted letter", |client, _| {
        (mail::units(client, letter) == 1)
            .then(|| mail::item(client, letter).ok())
            .flatten()
    })
    .await?;
    let gap = start.elapsed();
    let second = mail::post(sender, remaining.handle, at).await?;
    seen.note(&sender.take_events());
    let left = mail::units(sender, letter);
    require(
        first == ItemMoveOutcome::Moved
            && second == ItemMoveOutcome::Moved
            && gap < Duration::from_secs(1)
            && left == 0,
        (
            "expected two Moved under one second and zero letters left",
            first,
            second,
            gap,
            left,
            seen,
        ),
    )
}

async fn browse(client: &mut DevClientSession, n: u8) -> TestResult<depot::DepotReply> {
    client.service_liveness(GAP).await?;
    let mut seen = Seen::start(client);
    let reply = full_row_e08::depot_intent(
        client,
        DepotIntent {
            town: None,
            box_number: n,
            page: 0,
            action: DepotAction::Browse,
        },
    )
    .await
    .map_err(|e| format!("box {n} expected Opened page 0, saw {e}"))?;
    seen.note(&client.take_events());
    require(
        reply.outcome == DepotOutcome::Opened
            && reply.town.is_some()
            && reply.box_number == n
            && reply.page == 0,
        ("expected Opened local box page zero", n, &reply, seen),
    )?;
    Ok(reply)
}

// Player::getDepotLocker attaches getDepotChest(i,true) to every locker.
async fn shared(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let local = browse(client, 1).await?;
    let other = (1..=u16::MAX)
        .find(|&town| Some(town) != local.town && world.facts().has_depot_town(town))
        .ok_or("expected a second authored depot town, found none")?;
    let coin = mail::item(
        client,
        provisioning::item_reference(&provisioning::item_index()?, 3031)?,
    )?;
    client.service_liveness(GAP).await?;
    let moved = full_row_e08::depot_intent(
        client,
        DepotIntent {
            town: local.town,
            box_number: 1,
            page: 0,
            action: DepotAction::Deposit(coin.handle),
        },
    )
    .await?;
    require(
        moved.outcome == DepotOutcome::Moved,
        ("expected coin Moved", moved),
    )?;
    let page = browse(client, 1).await?;
    require(
        page.total == 1
            && page.entries.len() == 1
            && page.entries[0].count == 1
            && page.entries[0].definition == coin.item_definition_ref.get(),
        ("expected only one gold coin", coin, &page),
    )?;
    client.service_liveness(GAP).await?;
    let payload = depot::encode_depot_request(depot::DepotRequest {
        intent: DepotIntent {
            town: Some(other),
            box_number: 1,
            page: 0,
            action: DepotAction::Browse,
        },
        slot: None,
        cross_town: true,
    })
    .map_err(|e| format!("expected town {other} box 1 request, saw {e:?}"))?;
    let mut seen = Seen::start(client);
    let response = character_prep::command_unless_busy(
        client,
        depot::CAPABILITY_DEPOT_V1,
        depot::COMMAND_TYPE_DEPOT_INTENT,
        &payload,
    )
    .await?;
    seen.note(&client.take_events());
    require(
        response.status == CommandStatus::Accepted,
        ("expected second town Accepted", other, response.status),
    )?;
    let remote = depot::decode_depot_reply(&response.payload)
        .map_err(|e| format!("expected town {other} box 1 page, saw {e:?}"))?;
    require(
        remote.town == Some(other)
            && remote.outcome == DepotOutcome::Opened
            && remote.box_number == 1
            && remote.page == 0
            && remote.total == 1
            && remote.entries == page.entries,
        ("expected same chest in town", other, page, remote, seen),
    )
}

fn offset(at: TilePos, dx: i16, dy: i16, dz: i8) -> Option<TilePos> {
    Some(TilePos {
        x: at.x.checked_add_signed(dx)?,
        y: at.y.checked_add_signed(dy)?,
        floor: at.floor.checked_add(dz)?,
    })
}

type Landing = (TilePos, Option<StepDirection>);
impl Map {
    fn exists(&self, p: TilePos) -> bool {
        self.world.base().tile(p.x, p.y, p.floor).is_some()
    }
    fn mask(&self, p: TilePos) -> u8 {
        self.stairs.get(&p).copied().unwrap_or_default()
    }

    // Tile::queryDestination, including the two alternate stair probes before the tile below.
    fn stairs_exit(&self, p: TilePos) -> Option<(u8, TilePos)> {
        let m = self.mask(p);
        if m == 0 {
            return None;
        }
        let down = m & 1 != 0;
        let base = offset(p, 0, 0, if down { -1 } else { 1 })?;
        let (dx, dy) = if down && self.mask(offset(base, 0, -1, 0)?) & 32 != 0 {
            (0, -2)
        } else if down && self.mask(offset(base, -1, 0, 0)?) & 64 != 0 {
            (-2, 0)
        } else {
            let flags = if down { self.mask(base) } else { m };
            let sign = if down { -1 } else { 1 };
            let has = |bit: u8| i16::from(flags & bit != 0);
            (
                sign * (has(8) - has(16) + 2 * has(64)),
                sign * (has(4) - has(2) + 2 * has(32)),
            )
        };
        let end = offset(base, dx, dy, 0)?;
        if !self.exists(end) {
            return Some((5, p));
        }
        if self.mask(end) != 0 || self.world.floors().teleport(end).is_some() {
            return None;
        }
        Some((if down && (dx, dy) != (0, 0) { 3 } else { m }, end))
    }

    // Teleport::addThing checks the whole chain for cycles before turning the actor.
    fn portal_exit(&self, p: TilePos) -> Option<(u8, Landing)> {
        let mut path = std::collections::BTreeSet::new();
        let mut at = p;
        let mut facing = None;
        while let Some(next) = self.world.floors().teleport(at) {
            if !path.insert(at) {
                return None;
            }
            if !self.exists(next) {
                return (at == p).then_some((11, (at, None)));
            }
            facing = Some(if at.x > next.x {
                StepDirection::West
            } else {
                StepDirection::East
            });
            at = next;
        }
        let kind = if path.len() > 1 {
            9
        } else if !self.world.base().tile(at.x, at.y, at.floor)?.walkable() {
            10
        } else if at.x < p.x {
            6
        } else {
            7
        };
        Some((kind, (at, facing)))
    }

    fn stand(&self, kind: u8) -> Option<TilePos> {
        let portals = matches!(kind, 6 | 7 | 9..=11);
        let stand = |&via: &TilePos| {
            let actual = if portals {
                self.portal_exit(via)?.0
            } else {
                self.stairs_exit(via)?.0
            };
            if actual != kind || self.world.facts().house_id(via).is_some() {
                return None;
            }
            character_prep::nearby_start(self.world, via, |at| {
                at.x.abs_diff(via.x) + at.y.abs_diff(via.y) == 1
                    && more::clear(self.world, at)
                    && self.probe(at, kind).is_some_and(|(_, p, _)| p == via)
            })
        };
        if portals {
            self.portals.iter().find_map(stand)
        } else {
            self.stairs.keys().find_map(stand)
        }
    }

    fn probe(&self, at: TilePos, kind: u8) -> Option<(StepDirection, TilePos, Landing)> {
        for (dir, x, y) in [
            (StepDirection::North, 0, -1),
            (StepDirection::East, 1, 0),
            (StepDirection::South, 0, 1),
            (StepDirection::West, -1, 0),
        ] {
            let Some(p) = offset(at, x, y, 0) else {
                continue;
            };
            let exit = if self.world.floors().teleport(p).is_some() {
                self.portal_exit(p)
            } else {
                self.stairs_exit(p).map(|(k, end)| (k, (end, None)))
            };
            if let Some((k, landing)) = exit
                && k == kind
            {
                return Some((dir, p, landing));
            }
        }
        None
    }
}

async fn cross(client: &mut DevClientSession, map: &Map, kind: u8) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let (dir, via, (expected, facing)) = map
        .probe(from, kind)
        .ok_or_else(|| format!("expected transition {kind} next to {from:?}, absent"))?;
    client.service_liveness(GAP).await?;
    let mut seen = Seen::start(client);
    let outcome = client.step_retrying(dir).await?;
    seen.note(&client.take_events());
    seen.watch(client, GAP).await?;
    let actual = tile(client.world_spatial().actor_position)?;
    let facing = if via.floor != expected.floor {
        match (expected.x.cmp(&via.x), expected.y.cmp(&via.y)) {
            (std::cmp::Ordering::Less, std::cmp::Ordering::Equal) => Some(StepDirection::West),
            (std::cmp::Ordering::Greater, std::cmp::Ordering::Equal) => Some(StepDirection::East),
            (std::cmp::Ordering::Equal, std::cmp::Ordering::Less) => Some(StepDirection::North),
            (std::cmp::Ordering::Equal, std::cmp::Ordering::Greater) => Some(StepDirection::South),
            _ => None,
        }
    } else {
        facing
    };
    let turned = client.world_entities().and_then(|entities| {
        entities
            .iter()
            .find(|e| &e.entity.identity == entities.own_identity())
            .and_then(|e| match e.detail {
                EntityDetail::Actor { direction, .. }
                | EntityDetail::ActorWithIcons { direction, .. } => Some(direction),
                _ => None,
            })
    });
    require(
        outcome.disposition == StepDisposition::Moved
            && actual == expected
            && facing.is_none_or(|d| turned == Some(d)),
        (
            "from",
            from,
            "via",
            via,
            "expected Moved to",
            (expected, facing),
            "seen",
            (outcome.disposition, actual, turned, seen),
        ),
    )
}

// data/items/items.xml floorchange values. Keep the oracle independent of FloorTable.
fn flag(id: u16) -> u8 {
    match id {
        166
        | 167
        | 293
        | 294
        | 369..=370
        | 385
        | 394
        | 411..=412
        | 413..=414
        | 428
        | 432
        | 433
        | 434
        | 437..=438
        | 469
        | 476
        | 482..=483
        | 484
        | 485
        | 566..=567
        | 594
        | 595
        | 600..=601
        | 604..=605
        | 607
        | 609
        | 610
        | 615
        | 859
        | 868
        | 874
        | 877
        | 1066
        | 1067
        | 1080
        | 1156
        | 4823..=4826
        | 5081
        | 5544
        | 5691
        | 5731
        | 5763
        | 6127..=6130
        | 6172..=6173
        | 6754..=6756
        | 6917..=6924
        | 7053
        | 7181..=7182
        | 7476..=7479
        | 7515..=7518
        | 7520..=7521
        | 7522
        | 7729..=7736
        | 7737
        | 7755
        | 7767..=7768
        | 8144
        | 8658
        | 8690
        | 8709
        | 8932
        | 12203
        | 12236
        | 12799
        | 12961
        | 14133..=14135
        | 15145..=15146
        | 16265..=16272
        | 16696..=16703
        | 16785..=16792
        | 17239
        | 18642..=18649
        | 19143
        | 19220
        | 20259..=20263
        | 20328..=20332
        | 20344
        | 20469..=20473
        | 20488..=20489
        | 21034
        | 21342
        | 21344
        | 21971
        | 21972
        | 21973
        | 22157
        | 22748
        | 23364
        | 27628
        | 28655
        | 30452..=30453
        | 31168
        | 32020
        | 33709
        | 34166
        | 34255
        | 38831..=38832
        | 43372
        | 49161
        | 50069..=50072
        | 50082..=50085
        | 50121 => 1,
        1947
        | 1956
        | 1958
        | 1966
        | 1975
        | 1977
        | 5037
        | 5258
        | 6915
        | 7548
        | 8657
        | 8830
        | 10206
        | 11365
        | 11707
        | 13341
        | 13559
        | 13561
        | 13564
        | 13722
        | 14938
        | 15114
        | 15144
        | 16686
        | 16694
        | 17394
        | 18656
        | 19590
        | 20224
        | 20253
        | 20491
        | 20750
        | 21570
        | 22156
        | 22517
        | 22565
        | 23858
        | 24810
        | 25016
        | 27629
        | 28357
        | 29109
        | 29137
        | 30757
        | 30820
        | 30904
        | 30912
        | 31129
        | 33175
        | 33204
        | 33233
        | 33256
        | 36444
        | 37964
        | 39721
        | 39919
        | 40262
        | 40281
        | 40296
        | 40428
        | 42391
        | 42619
        | 42965
        | 43130
        | 44896
        | 44942
        | 45154
        | 49657
        | 49778..=49779
        | 49937
        | 50547
        | 51875
        | 53431 => 2,
        1954
        | 1964
        | 1973
        | 5039
        | 6913
        | 7546
        | 13585
        | 13588
        | 13591
        | 13720
        | 14936
        | 15112
        | 16684
        | 16692
        | 18654
        | 20124
        | 20333..=20336
        | 20494
        | 20753
        | 21568
        | 23864
        | 24812
        | 25022
        | 28363
        | 29115
        | 29143
        | 30763
        | 30826
        | 30910
        | 30918
        | 33181
        | 33210
        | 33239
        | 33262
        | 34165
        | 36450
        | 37970
        | 39925
        | 40434
        | 42397
        | 42623
        | 42971
        | 43134
        | 44902
        | 44948
        | 45160
        | 49663
        | 49943
        | 50555
        | 53441 => 4,
        1950 | 1960 | 1969 | 2194 | 2196 | 5033 | 6909 | 7542 | 13576 | 13579 | 13582 | 13716
        | 14932 | 15108 | 16680 | 16688 | 18650 | 20496 | 20755 | 21564 | 23862 | 24806 | 25020
        | 28361 | 29113 | 29141 | 30761 | 30824 | 30908 | 30916 | 31907 | 33179 | 33208 | 33237
        | 33260 | 36448 | 37968 | 39923 | 40263 | 40279 | 40432 | 42395 | 42632 | 42969 | 44900
        | 44946 | 45158 | 49661 | 49941 | 50553 => 8,
        1952
        | 1962
        | 1971
        | 1978
        | 2192
        | 2198
        | 5035
        | 5257
        | 5259
        | 6911
        | 7544
        | 7881
        | 7887
        | 8831
        | 11709
        | 13342
        | 13567
        | 13570
        | 13573
        | 13718
        | 14934
        | 15110
        | 16682
        | 16690
        | 17230
        | 17395
        | 18652
        | 19591
        | 20225
        | 20254
        | 20492
        | 20751
        | 21566
        | 22566
        | 22749
        | 23860
        | 24808
        | 25018
        | 28359
        | 29111
        | 29139
        | 30759
        | 30822
        | 30906
        | 30914
        | 31130
        | 33177
        | 33206
        | 33235
        | 33258
        | 36446
        | 37966
        | 39722
        | 39921
        | 40298
        | 40302
        | 40430
        | 42393
        | 42621
        | 42967
        | 43132
        | 44898
        | 44943
        | 45156
        | 49659
        | 49782..=49783
        | 49939
        | 50551
        | 51877
        | 54578
        | 54581 => 16,
        855 | 7888 | 20256 | 49776..=49777 => 32,
        856 | 20255 | 49780..=49781 => 64,
        _ => 0,
    }
}

// Mailbox::sendItem preserves the writer and original address across the stamp.
async fn writer(client: &mut DevClientSession, author: &Result<String, String>) -> TestResult {
    use oteryn_protocol_oteryn::{container_tree as tree, item_inscription as text};
    let expected = author
        .as_ref()
        .map_err(|e| format!("expected sender name, saw {e}"))?;
    let address = format!("{}\nThais", player_name(client)?);
    client.service_liveness(GAP).await?;
    let opened = full_row_a10::accepted(
        client,
        tree::CAPABILITY_INBOX_CONTAINER_V1,
        tree::COMMAND_TYPE_INBOX_CONTAINER_OPEN,
        &[],
    )
    .await?;
    let state = tree::decode_container_view_result(&opened);
    require(
        matches!(state, Ok(tree::ContainerViewOutcome::Opened)),
        ("expected open inbox", state),
    )?;
    let handle = character_prep::await_state(client, "expected stamped letter 3506", |c, _| {
        let views = c.session_mut().container_views()?;
        views
            .views
            .iter()
            .flat_map(|v| &v.entries)
            .find(|e| e.appearance_id == 3506)
            .map(|e| e.handle.get())
    })
    .await?;
    let payload = text::Request {
        item_handle: handle,
    }
    .encode()
    .ok_or("expected readable stamped handle, invalid")?;
    client.service_liveness(GAP).await?;
    let mut seen = Seen::start(client);
    let bytes = full_row_a10::accepted(
        client,
        text::CAPABILITY_ITEM_INSCRIPTION_ATTRIBUTION_V1,
        text::COMMAND_TYPE_ITEM_INSCRIPTION_ATTRIBUTION,
        &payload,
    )
    .await?;
    seen.note(&client.take_events());
    let read = text::Reply::decode(&bytes).ok_or("expected inscription, malformed reply")?;
    require(
        read.writer_name.as_ref() == Some(expected) && read.text == address,
        (
            "expected stamped writer and text",
            expected,
            address,
            read,
            seen,
        ),
    )
}

fn entrance(world: &BundleWorld, at: TilePos) -> Option<(StepDirection, TilePos)> {
    if world.facts().house_id(at).is_some() {
        return None;
    }
    for (dir, x, y) in [
        (StepDirection::North, 0, -1),
        (StepDirection::East, 1, 0),
        (StepDirection::South, 0, 1),
        (StepDirection::West, -1, 0),
    ] {
        let Some(p) = offset(at, x, y, 0) else {
            continue;
        };
        if let Some(id) = world.facts().house_id(p)
            && world.facts().house_door(p, id).is_some()
        {
            return Some((dir, p));
        }
    }
    None
}

// HouseTile::queryAdd checks invitation before ordinary collision.
async fn uninvited(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    approach(client, world, |at| entrance(world, at).is_some()).await?;
    let from = tile(client.world_spatial().actor_position)?;
    let (dir, door) = entrance(world, from).ok_or("expected house door, none adjacent")?;
    client.service_liveness(GAP).await?;
    let mut seen = Seen::start(client);
    let step = client.step_retrying(dir).await?;
    seen.note(&client.take_events());
    let cue = seen
        .require(
            client,
            Duration::from_secs(2),
            &[Cue::Text("You are not invited.".into())],
        )
        .await;
    let at = tile(client.world_spatial().actor_position)?;
    require(
        cue.is_ok() && at == from && step.disposition != StepDisposition::Moved,
        (
            "house door",
            door,
            "expected You are not invited. and stay at",
            from,
            step.disposition,
            at,
            seen,
        ),
    )
}

// ProtocolGame::canSee, same floor. Compare both inclusive edges only where
// the authored map actually has cells, including the first cells outside.
fn view(client: &mut DevClientSession, world: &BundleWorld, horizontal: bool) -> TestResult {
    let p = client.world_spatial().actor_position;
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("expected map around player, absent")?;
    let center = tile(p)?;
    let mut expected = std::collections::BTreeSet::new();
    for x in -8..=9 {
        for y in -6..=7 {
            if let Some(at) = offset(center, x, y, 0)
                && world.base().tile(at.x, at.y, at.floor).is_some()
            {
                expected.insert(if horizontal { x } else { y });
            }
        }
    }
    let actual = map
        .tiles
        .iter()
        .filter(|t| t.position.floor == p.floor)
        .map(|t| {
            if horizontal {
                t.position.x - p.x
            } else {
                t.position.y - p.y
            }
        })
        .collect::<std::collections::BTreeSet<_>>();
    let expected = expected
        .into_iter()
        .map(i32::from)
        .collect::<std::collections::BTreeSet<_>>();
    require(
        actual == expected,
        ("map at", p, "expected occupied offsets", expected, actual),
    )
}

// Tile::addThing prepends down items. GetTileDescription emits ground, self,
// then the first eight down items. Drop via the same ground drag as posting.
async fn stack(client: &mut DevClientSession, start: usize, end: usize) -> TestResult {
    let index = provisioning::item_index()?;
    let p = client.world_spatial().actor_position;
    let here = tile(p)?;
    let cell = |c: &mut DevClientSession| -> TestResult<Vec<u16>> {
        let map = c
            .session_mut()
            .world_map_snapshot()
            .ok_or("expected map, absent")?;
        let t = map
            .tiles
            .iter()
            .find(|t| t.position == p)
            .ok_or("expected own tile, absent")?;
        Ok(t.items.iter().map(|i| i.appearance_id).collect())
    };
    let ground = cell(client)?
        .first()
        .copied()
        .ok_or("expected ground, empty tile")?;
    let mut seen = Seen::start(client);
    for n in start..end {
        let id = if n == 1 { 3003 } else { 2920 };
        seen.watch(client, GAP).await?;
        let definition = provisioning::item_reference(&index, id)?;
        let item = mail::item(client, definition)?;
        let before = mail::units(client, definition);
        let result = mail::post(client, item.handle, here).await?;
        seen.note(&client.take_events());
        require(
            result == ItemMoveOutcome::Moved,
            ("drop expected Moved", n, id, result, &seen),
        )?;
        character_prep::await_state(client, "drop inventory update", |client, events| {
            seen.note(&events);
            (mail::units(client, definition) + 1 == before).then_some(())
        })
        .await?;
    }
    seen.watch(client, GAP).await?;
    let mut expected = vec![ground];
    expected.extend(
        (0..end)
            .rev()
            .take(8)
            .map(|n| if n == 1 { 3003 } else { 2920 }),
    );
    let actual = cell(client)?;
    let own = client.world_entities().is_some_and(|v| {
        v.iter()
            .any(|e| &e.entity.identity == v.own_identity() && e.position == p)
    });
    require(
        own && actual == expected,
        (
            "expected self plus ordered items",
            p,
            expected,
            own,
            actual,
            seen,
        ),
    )
}
