//! A31, second part: the boss rooms behind a lever.
//!
//! `a31_rooms.tsv` lists every lever room of Crystal whose entry data is in
//! content/encounters/bosses/crystal-lever-candidates.json and whose script gives the lever a tile.
//! Every row names its Crystal script. The rules are those of `BossLever:onUse`
//! (crystal data/libs/functions/boss_lever.lua:149-283), in that order: who stands on no pad gets
//! nothing, then the taken room, the number of players, the level and the cooldown.
//!
//! A room needs its whole time limit (15 to 25 minutes), so the default batch is one room. Both
//! Bakragore levers open the same room: they need a node each.
use super::*;
use full_row_a17::{Steps, require};
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{
    world_map::MapOrigin,
    world_object::{UseDisposition, WorldObjectTarget, encode_use_intent},
};
use seen::{Cue, Seen};
use tokio::time::Instant;

const TABLE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tools/qualification/cue_audit/a31_rooms.tsv"
));
const ACCOUNTS: [&str; 4] = [
    "NODE_BOOT_P01_ACCOUNT",
    "NODE_BOOT_P02_ACCOUNT",
    "NODE_BOOT_C08_ACCOUNT",
    "NODE_BOOT_W02_ACCOUNT",
];
/// Pulls the lever. Level 1000, as `STRONG` and `THIRD` are.
const LEADER: usize = 0;
const STRONG: usize = 1;
/// Level 8.
const WEAK: usize = 2;
const THIRD: usize = 3;
const WEAK_LEVEL: u32 = 8;
/// Lever appearances of the rooms, left and right.
const LEVERS: [u32; 10] = [
    2772, 2773, 8911, 8912, 8913, 8914, 9110, 9125, 28_888, 31_484,
];
const POFF: u32 = 3;
const ROOM_STEPS: [&str; 6] = [
    "room-entry",
    "room-arrival",
    "room-taken",
    "room-relog",
    "room-time-limit",
    "room-cooldown",
];

type Team = [Option<DevClientSession>; 4];

struct Room {
    key: &'static str,
    name: &'static str,
    lever: TilePos,
    pads: Vec<TilePos>,
    arrivals: Vec<TilePos>,
    boss: Option<TilePos>,
    area: (TilePos, TilePos),
    exit: TilePos,
    level: u32,
    min_players: usize,
    cooldown_s: u64,
    limit_s: u64,
    source: &'static str,
}

impl Room {
    /// In the zone that Crystal watches. A zone may span floors.
    fn holds(&self, at: TilePos) -> bool {
        let (from, to) = self.area;
        let floors = from.floor.min(to.floor)..=from.floor.max(to.floor);
        (from.x..=to.x).contains(&at.x)
            && (from.y..=to.y).contains(&at.y)
            && floors.contains(&at.floor)
    }

    /// The players arrive outside the watched zone and fight through other places first.
    fn staged(&self) -> bool {
        !self.arrivals.iter().all(|&at| self.holds(at))
    }

    fn arrival(&self, pad: usize) -> TestResult<TilePos> {
        Ok(self.arrivals.get(pad).copied().ok_or("arrival absent")?)
    }

    fn pad(&self, pad: usize) -> TestResult<TilePos> {
        Ok(self.pads.get(pad).copied().ok_or("pad absent")?)
    }

    /// Who goes in on the first three pads, and who comes too late.
    fn teams(&self) -> ([usize; 3], usize) {
        // A room without a level takes the level 8 player in.
        if self.level <= WEAK_LEVEL {
            ([LEADER, WEAK, THIRD], STRONG)
        } else {
            ([LEADER, STRONG, THIRD], WEAK)
        }
    }

    fn taken(&self) -> Cue {
        advance(format!(
            "There's already someone fighting with {}.",
            self.name
        ))
    }
}

/// `MESSAGE_EVENT_ADVANCE`
fn advance(text: String) -> Cue {
    Cue::TextAs("advance".to_owned(), text)
}

fn parse_tile(text: &str) -> TestResult<TilePos> {
    let [x, y, floor] = text.split(',').collect::<Vec<_>>()[..] else {
        return Err(format!("expected a tile, saw {text:?}").into());
    };
    Ok(TilePos {
        x: x.parse()?,
        y: y.parse()?,
        floor: -floor.parse::<i8>()?,
    })
}

fn parse_tiles(text: &str) -> TestResult<Vec<TilePos>> {
    text.split(';').map(parse_tile).collect()
}

fn rooms() -> TestResult<Vec<Room>> {
    TABLE
        .lines()
        .skip(1)
        .map(|line| -> TestResult<Room> {
            let [
                key,
                name,
                lever,
                pads,
                arrivals,
                boss,
                area,
                exit,
                level,
                min_players,
                cooldown,
                limit,
                source,
            ] = line.split('\t').collect::<Vec<_>>()[..]
            else {
                return Err(format!("a31_rooms.tsv row {line:?}").into());
            };
            let [from, to] = parse_tiles(area)?[..] else {
                return Err(format!("a31_rooms.tsv area {area:?}").into());
            };
            Ok(Room {
                key,
                name,
                lever: parse_tile(lever)?,
                pads: parse_tiles(pads)?,
                arrivals: parse_tiles(arrivals)?,
                boss: (!boss.is_empty()).then(|| parse_tile(boss)).transpose()?,
                area: (from, to),
                exit: parse_tile(exit)?,
                level: level.parse()?,
                min_players: min_players.parse()?,
                cooldown_s: cooldown.parse()?,
                limit_s: limit.parse()?,
                source,
            })
        })
        .collect()
}

pub(super) async fn run(steps: &mut Steps, scope: &SeamClients<'_>) {
    let Some(chosen) = steps
        .check("room-batch", 5, async {
            full_row_a31::batch(rooms()?, "0:1")
        })
        .await
    else {
        return;
    };
    character_prep::declare_seeded(
        "A31.full",
        "three-level-1000-knights,level-8-knight,player-positions",
        "the quest way to each lever is not under test; every pull, walk into the room, refusal \
         and exit is played",
    );
    let Some((accounts, characters)) = steps
        .check("room-players", 90, async {
            let mut accounts = Vec::new();
            let mut characters = Vec::new();
            for account in ACCOUNTS {
                let player = character_prep::dedicated_character(scope, account).await?;
                let own = player.clients(scope);
                accounts.extend_from_slice(own.accounts);
                characters.extend_from_slice(own.characters);
            }
            Ok((accounts, characters))
        })
        .await
    else {
        return;
    };
    let clients = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*scope
    };
    let Some(world) = steps
        .check("room-world", 100, async {
            full_e2ef7::qualification_world(scope)
        })
        .await
    else {
        return;
    };
    let ready = steps
        .check("room-builds", 900, async {
            for strong in [LEADER, STRONG, THIRD] {
                let mut client = creature_sweep::prepare_hunter(&clients, strong).await?;
                harness_support::seed_logout(&mut client).await?;
            }
            character_prep::prepare_build(&clients, WEAK, WEAK_LEVEL, "knight-level8").await
        })
        .await;
    if ready.is_none() {
        return;
    }
    for room in &chosen {
        evidence(&format!(
            "A31_ROOM key={} lever={:?} level={} players={}..={} cooldown_s={} limit_s={} \
             crystal={}",
            room.key,
            room.lever,
            room.level,
            room.min_players,
            room.pads.len(),
            room.cooldown_s,
            room.limit_s,
            room.source
        ));
        let mut team = Team::default();
        Box::pin(play(steps, &clients, world, room, &mut team)).await;
        steps
            .check("room-left", 90, named(room, leave(&mut team)))
            .await;
    }
}

/// Puts the room's name before the error.
async fn named<T>(room: &Room, action: impl Future<Output = TestResult<T>>) -> TestResult<T> {
    action
        .await
        .map_err(|error| format!("{} ({}): {error}", room.key, room.source).into())
}

async fn play(
    steps: &mut Steps,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    room: &Room,
    team: &mut Team,
) {
    steps
        .check(
            "room-wrong-tile",
            150,
            named(room, wrong_tile(clients, world, room, team)),
        )
        .await;
    if room.level > WEAK_LEVEL {
        steps
            .check(
                "room-level",
                150,
                named(room, too_low(clients, world, room, team)),
            )
            .await;
    } else {
        evidence(&format!(
            "A31_NOT_APPLICABLE room={} check=level-refusal crystal-level={}",
            room.key, room.level
        ));
    }
    let (inside, rival) = room.teams();
    if room.min_players > inside.len() {
        steps
            .check(
                "room-too-few",
                200,
                named(room, too_few(clients, world, room, team, inside)),
            )
            .await;
        steps.blocked(
            &ROOM_STEPS,
            "five-players-with-the-Liquid-Death-quest-state;this-row-plays-four",
        );
        return;
    }
    let entered = steps
        .check(
            "room-entry",
            200,
            named(room, enter(clients, world, room, team, inside)),
        )
        .await;
    let Some((entered, wrong)) = entered else {
        steps.blocked(&ROOM_STEPS[1..], "no-entry-into-the-room");
        return;
    };
    // The players are in, so the later steps run although a tile or the boss may be wrong.
    steps
        .check(
            "room-arrival",
            1,
            named(room, async { require(wrong.is_empty(), wrong) }),
        )
        .await;
    if room.staged() {
        evidence(&format!(
            "A31_NOT_CHECKED room={} checks=taken,relog,time-limit reason=the players arrive \
             outside the watched zone and the stages before the boss are not played",
            room.key
        ));
    } else {
        steps
            .check(
                "room-taken",
                150,
                named(room, taken(clients, world, room, team, rival)),
            )
            .await;
        steps
            .check(
                "room-relog",
                260,
                named(room, relog(clients, world, room, team, inside[2])),
            )
            .await;
        let seen = steps
            .check(
                "room-time-limit",
                room.limit_s + 240,
                named(room, time_limit(clients, world, room, team, entered)),
            )
            .await;
        if seen == Some(false) {
            steps.blocked(
                &["room-time-limit"],
                "a-player-alive-in-the-room-at-the-limit;the-boss-killed-them-all",
            );
        }
    }
    steps
        .check(
            "room-cooldown",
            300,
            named(room, cooldown(clients, world, room, team, entered)),
        )
        .await;
}

/// Everybody logs out at the same time, after the fight lock when there is one.
async fn leave(team: &mut Team) -> TestResult {
    async fn quit(slot: &mut Option<DevClientSession>) -> TestResult {
        match slot.take() {
            Some(mut client) => full_row_p05::logout_after_combat(&mut client).await,
            None => Ok(()),
        }
    }
    let [a, b, c, d] = team;
    let (a, b, c, d) = tokio::join!(quit(a), quit(b), quit(c), quit(d));
    a?;
    b?;
    c?;
    d
}

async fn service(team: &mut Team, seen: &mut [Seen; 4]) -> TestResult {
    for (slot, seen) in team.iter_mut().zip(seen) {
        if let Some(client) = slot {
            client.service_liveness(Duration::from_millis(25)).await?;
            seen.note(&client.take_events());
        }
    }
    Ok(())
}

/// Logs in `player` at `at` while the others stay connected.
async fn place(
    clients: &SeamClients<'_>,
    team: &mut Team,
    player: usize,
    at: TilePos,
) -> TestResult {
    let fresh = async {
        character_prep::place_released_character(clients, player, "A31", at, "boss-lever").await?;
        let tag = 0x31_u8.saturating_add(u8::try_from(player)?);
        connect_character(clients, tag, player).await
    };
    let client = with_team_alive(team, fresh).await?;
    let here = tile(client.world_spatial().actor_position)?;
    if let Some(slot) = team.get_mut(player) {
        *slot = Some(client);
    }
    require(
        here == at,
        ("player", player, "expected at login", at, "saw", here),
    )
}

async fn with_team_alive<T>(
    team: &mut Team,
    action: impl Future<Output = TestResult<T>>,
) -> TestResult<T> {
    let mut action = std::pin::pin!(action);
    let mut seen: [Seen; 4] = Default::default();
    loop {
        // A short turn for the action, then one for each session. Only the wait is dropped.
        if let Ok(done) = tokio::time::timeout(Duration::from_millis(50), &mut action).await {
            return done;
        }
        service(team, &mut seen).await?;
    }
}

async fn stage(
    clients: &SeamClients<'_>,
    team: &mut Team,
    places: &[(usize, TilePos)],
) -> TestResult {
    // Every session is given up in any case, and the placing waits until the character is released:
    // a refused logout after a fight says nothing about the next check.
    if let Err(error) = leave(team).await {
        evidence(&format!("A31_LEAVE refused={error}"));
    }
    for &(player, at) in places {
        place(clients, team, player, at).await?;
    }
    Ok(())
}

fn here(team: &Team, player: usize) -> TestResult<TilePos> {
    let client = team
        .get(player)
        .and_then(Option::as_ref)
        .ok_or("player not connected")?;
    tile(client.world_spatial().actor_position)
}

/// The lever as the client is shown it: its place in the stack and its revision. The topmost
/// object is taken when no known lever lies there.
fn lever(client: &mut DevClientSession, at: TilePos) -> TestResult<(u8, u64)> {
    let mut items = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("no live map")?
        .tiles
        .into_iter()
        .filter(|shown| tile(shown.position).ok() == Some(at))
        .flat_map(|shown| shown.items)
        .filter_map(|item| match item.origin {
            MapOrigin::BaseOrdinal {
                ordinal,
                object_revision,
            } => Some((ordinal, object_revision, u32::from(item.appearance_id))),
            _ => None,
        })
        .collect::<Vec<_>>();
    items.sort_unstable();
    items
        .iter()
        .rfind(|(_, _, id)| LEVERS.contains(id))
        .or(items.last())
        .map(|&(ordinal, revision, _)| (ordinal, revision))
        .ok_or_else(|| format!("the map shows no lever at {at:?}").into())
}

/// `player` uses the lever. Returns what every player of the team was shown within two seconds.
async fn pull(
    world: &BundleWorld,
    room: &Room,
    team: &mut Team,
    player: usize,
) -> TestResult<([Seen; 4], UseDisposition)> {
    let mut seen: [Seen; 4] = Default::default();
    // The map of the first view follows the login.
    for _ in 0..10 {
        service(team, &mut seen).await?;
    }
    let mut seen: [Seen; 4] = Default::default();
    let mut attempt = 1;
    let answer = loop {
        let client = team
            .get_mut(player)
            .and_then(Option::as_mut)
            .ok_or("player not connected")?;
        let (ordinal, expected_revision) = lever(client, room.lever)?;
        let key = crate::map::view::placement_key(room.lever, ordinal).ok_or("lever key")?;
        let mut placement = world.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let payload = encode_use_intent(&WorldObjectTarget {
            placement,
            expected_revision,
        })
        .map_err(|error| format!("lever use encode: {error:?}"))?;
        let reply = character_prep::use_payload_unless_busy(client, &payload).await?;
        let answer = crate::qualification::decode_use_reply(&reply.payload)
            .map_err(|error| format!("lever reply {reply:?}: {error}"))?;
        evidence(&format!(
            "A31_PULL room={} player={player} ordinal={ordinal} revision={expected_revision} \
             attempt={attempt} status={:?} disposition={answer:?}",
            room.key, reply.status
        ));
        if answer != UseDisposition::StaleState || attempt == 3 {
            break answer;
        }
        // The lever changed after the client saw it: a player looks again and pulls again.
        attempt += 1;
        service(team, &mut seen).await?;
    };
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until {
        service(team, &mut seen).await?;
    }
    Ok((seen, answer))
}

/// A refused team stays where it is, and the player reads `cues`.
fn refused(
    team: &Team,
    seen: &[Seen; 4],
    places: &[(usize, TilePos)],
    cues: &[(usize, Cue)],
) -> TestResult {
    let mut wrong = Vec::new();
    for &(player, at) in places {
        let now = here(team, player)?;
        if now != at {
            wrong.push(format!(
                "player {player} expected to stay at {at:?}, saw {now:?}"
            ));
        }
    }
    for (player, cue) in cues {
        let shown = seen.get(*player).ok_or("no record of this player")?;
        if !shown.missing(std::slice::from_ref(cue)).is_empty() {
            wrong.push(format!(
                "player {player} expected {cue:?}, saw {:?}",
                shown.texts
            ));
        }
    }
    require(wrong.is_empty(), wrong)
}

fn poff_at(seen: &Seen, at: TilePos) -> bool {
    seen.effects
        .iter()
        .any(|&(place, id)| id == POFF && tile(place).ok() == Some(at))
}

/// boss_lever.lua:151-159: nothing happens, and no rule is named.
async fn wrong_tile(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    room: &Room,
    team: &mut Team,
) -> TestResult {
    let beside = (-1_i16..=1)
        .flat_map(|dx| (-1_i16..=1).map(move |dy| (dx, dy)))
        .filter_map(|(dx, dy)| {
            Some(TilePos {
                x: room.lever.x.checked_add_signed(dx)?,
                y: room.lever.y.checked_add_signed(dy)?,
                floor: room.lever.floor,
            })
        })
        .find(|&at| at != room.lever && !room.pads.contains(&at) && world.enterable(at));
    let Some(beside) = beside else {
        evidence(&format!(
            "A31_NOT_APPLICABLE room={} check=wrong-tile reason=every free tile beside the lever \
             is a pad",
            room.key
        ));
        return Ok(());
    };
    stage(clients, team, &[(LEADER, beside)]).await?;
    let (seen, answer) = pull(world, room, team, LEADER).await?;
    refused(team, &seen, &[(LEADER, beside)], &[])?;
    require(
        answer != UseDisposition::Committed,
        ("expected no success from", beside, "saw", answer),
    )?;
    let rules = ["fighting with", "need to be level", "to wait", "qualified"];
    let texts = &seen[LEADER].texts;
    require(
        !texts
            .iter()
            .any(|(_, text)| rules.iter().any(|rule| text.contains(rule))),
        ("expected no boss text from", beside, "saw", texts),
    )
}

/// boss_lever.lua:183-188: the low player and the one at the lever both read the level.
async fn too_low(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    room: &Room,
    team: &mut Team,
) -> TestResult {
    let places = [(LEADER, room.pad(0)?), (WEAK, room.pad(1)?)];
    stage(clients, team, &places).await?;
    let (seen, _) = pull(world, room, team, LEADER).await?;
    let text = format!("All players need to be level {} or higher.", room.level);
    refused(
        team,
        &seen,
        &places,
        &[(LEADER, advance(text.clone())), (WEAK, advance(text))],
    )
}

/// boss_lever.lua:218-225 with lever.lua:112-163, which takes the player of every pad: every player on a pad reads the number and sees smoke on the pad.
async fn too_few(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    room: &Room,
    team: &mut Team,
    inside: [usize; 3],
) -> TestResult {
    let places = on_pads(room, inside)?;
    stage(clients, team, &places).await?;
    let (seen, _) = pull(world, room, team, LEADER).await?;
    let text = format!(
        "You need {} qualified players for this challenge.",
        room.min_players
    );
    let cues = inside.map(|player| (player, advance(text.clone())));
    refused(team, &seen, &places, &cues)?;
    for (_, pad) in places {
        require(
            poff_at(&seen[LEADER], pad),
            ("expected smoke (3) on", pad, "saw", &seen[LEADER].effects),
        )?;
    }
    Ok(())
}

fn on_pads(room: &Room, inside: [usize; 3]) -> TestResult<[(usize, TilePos); 3]> {
    let [a, b, c] = inside;
    Ok([(a, room.pad(0)?), (b, room.pad(1)?), (c, room.pad(2)?)])
}

/// Three players go in together, each to the tile of his pad, and the boss is there.
async fn enter(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    room: &Room,
    team: &mut Team,
    inside: [usize; 3],
) -> TestResult<(Instant, Vec<String>)> {
    stage(clients, team, &on_pads(room, inside)?).await?;
    let (seen, answer) = pull(world, room, team, LEADER).await?;
    let entered = Instant::now();
    require(
        answer == UseDisposition::Committed,
        (
            "expected the lever to open the room, saw",
            answer,
            &seen[LEADER].texts,
        ),
    )?;
    let mut wrong = Vec::new();
    for (pad, player) in inside.into_iter().enumerate() {
        let (now, want) = (here(team, player)?, room.arrival(pad)?);
        if player == LEADER && !full_row_a17::within(now, want, 1) {
            return Err(format!("expected arrival at {want:?}, saw {now:?}").into());
        }
        // Player:teleportTo puts all of them on the same tile, and only an own step leaves it.
        if now != want {
            wrong.push(format!(
                "player {player} expected arrival at {want:?}, saw {now:?}"
            ));
        }
    }
    let arrival = room.arrival(0)?;
    match room.boss {
        Some(at) if full_row_a18::in_view(arrival, at) => {
            let client = team[LEADER].as_ref().ok_or("player not connected")?;
            let near = client
                .world_entities()
                .ok_or("no spatial view")?
                .iter()
                .filter(|entity| creature_sweep::creature_named(entity, room.name))
                .map(|entity| tile(entity.position))
                .collect::<TestResult<Vec<_>>>()?;
            // It walks from its first second on, but not out of the room.
            if near.len() != 1 || !near.iter().all(|&at| room.holds(at)) {
                wrong.push(format!(
                    "expected one {} in the room from {at:?}, saw {near:?}",
                    room.name
                ));
            }
        }
        boss => evidence(&format!(
            "A31_NOT_CHECKED room={} check=boss-present reason=out of view from the arrival \
             boss={boss:?} arrival={arrival:?}",
            room.key
        )),
    }
    Ok((entered, wrong))
}

/// The second team reads who is fighting and stays outside.
async fn taken(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    room: &Room,
    team: &mut Team,
    rival: usize,
) -> TestResult {
    let pad = room.pad(0)?;
    place(clients, team, rival, pad).await?;
    let (seen, _) = pull(world, room, team, rival).await?;
    let result = refused(team, &seen, &[(rival, pad)], &[(rival, room.taken())]);
    quit_one(team, rival).await?;
    result
}

async fn quit_one(team: &mut Team, player: usize) -> TestResult {
    let Some(mut client) = team.get_mut(player).and_then(Option::take) else {
        return Ok(());
    };
    with_team_alive(team, full_row_p05::logout_after_combat(&mut client)).await
}

/// A player who died stands at his temple or has no health left.
fn died(client: &DevClientSession, temple: TilePos) -> TestResult<bool> {
    let at = tile(client.world_spatial().actor_position)?;
    Ok(client
        .actor_vitals()
        .is_some_and(|vitals| vitals.health == 0)
        || full_row_a17::within(at, temple, 10))
}

/// Who leaves the game in the room comes back in the room: Crystal's login has no rule for it
/// (data/scripts/creaturescripts/player/login.lua:174-182 only joins the boss statistics again and
/// shortens the boss timer after a server save). Who died there comes back at his temple.
async fn relog(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    room: &Room,
    team: &mut Team,
    player: usize,
) -> TestResult {
    let temple = character_prep::home_temple(clients, player, world).await?;
    let left = quit_one(team, player).await;
    evidence(&format!(
        "A31_RELOG room={} player={player} logout={left:?}",
        room.key
    ));
    let again = async {
        wait_character_released(clients, player).await?;
        connect_character(clients, 0x3a, player).await
    };
    let client = with_team_alive(team, again).await?;
    let at = tile(client.world_spatial().actor_position)?;
    let dead = died(&client, temple)?;
    if let Some(slot) = team.get_mut(player) {
        *slot = Some(client);
    }
    evidence(&format!(
        "A31_RELOG room={} player={player} died={dead} at={at:?}",
        room.key
    ));
    require(
        dead || room.holds(at),
        ("expected a place in the room", room.area, "saw", at),
    )
}

/// boss_lever.lua:277-280: at the limit everybody in the room goes to the exit, not before.
/// `false` when nobody lived that long.
async fn time_limit(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    room: &Room,
    team: &mut Team,
    entered: Instant,
) -> TestResult<bool> {
    let limit = entered + Duration::from_secs(room.limit_s);
    let early = limit - Duration::from_secs(5);
    let late = limit + Duration::from_secs(10);
    verdict::Harness::global().bounded_wait(late, "boss-room-time-limit");
    let mut temples = Vec::new();
    for player in 0..team.len() {
        temples.push(character_prep::home_temple(clients, player, world).await?);
    }
    let mut seen: [Seen; 4] = Default::default();
    while Instant::now() < late {
        service(team, &mut seen).await?;
        for (player, &temple) in temples.iter().enumerate() {
            let Some(slot) = team.get_mut(player) else {
                continue;
            };
            let Some(client) = slot.as_ref() else {
                continue;
            };
            let at = tile(client.world_spatial().actor_position)?;
            if client
                .actor_vitals()
                .is_some_and(|vitals| vitals.health == 0)
            {
                // The server puts him at his temple next.
                continue;
            }
            if full_row_a17::within(at, temple, 10) {
                let left = quit_one(team, player).await;
                evidence(&format!(
                    "A31_DIED room={} player={player} after_s={} logout={left:?}",
                    room.key,
                    entered.elapsed().as_secs()
                ));
                continue;
            }
            if Instant::now() < early && !room.holds(at) {
                return Err(format!(
                    "player {player} left the room alive after {} s, limit {} s, and stands at \
                     {at:?}",
                    entered.elapsed().as_secs(),
                    room.limit_s
                )
                .into());
            }
            let hurt = client
                .actor_vitals()
                .is_some_and(|vitals| vitals.health.saturating_mul(2) < vitals.max_health);
            // A heal may take 90 s, so none starts just before the limit.
            if player != WEAK && hurt && Instant::now() + Duration::from_secs(100) < limit {
                let Some(mut client) = slot.take() else {
                    continue;
                };
                let healed =
                    with_team_alive(team, creature_sweep::restore_fixture_health(&mut client))
                        .await;
                if let Err(error) = healed {
                    evidence(&format!(
                        "A31_HEAL room={} player={player} failed={error}",
                        room.key
                    ));
                }
                if let Some(slot) = team.get_mut(player) {
                    *slot = Some(client);
                }
            }
        }
        if team.iter().all(Option::is_none) {
            return Ok(false);
        }
    }
    let mut wrong = Vec::new();
    for player in 0..team.len() {
        if team.get(player).is_some_and(Option::is_some) {
            let at = here(team, player)?;
            if at != room.exit {
                wrong.push((player, at));
            }
        }
    }
    require(
        wrong.is_empty(),
        ("expected at the limit the exit", room.exit, "saw", wrong),
    )?;
    Ok(true)
}

/// data/libs/functions/game.lua:137-170. Its " and" never appears: the pattern `, [%a%d]+$` at line
/// 164 cannot match a last part such as "5 seconds", which has a space.
fn time_in_words(seconds: u64) -> String {
    let unit = |count: u64, name: &str| {
        (count > 0).then(|| format!("{count} {name}{}", if count > 1 { "s" } else { "" }))
    };
    let parts = [
        unit(seconds / 86_400, "day"),
        unit(seconds / 3_600 % 24, "hour"),
        unit(seconds / 60 % 60, "minute"),
        unit(seconds % 60, "second"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    if parts.is_empty() {
        "0 second".to_owned()
    } else {
        parts.join(", ")
    }
}

/// boss_lever.lua:190-209: both entered before, so both wait. The one at the lever reads his own
/// time and that of the other, and smoke rises on both pads.
async fn cooldown(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    room: &Room,
    team: &mut Team,
    entered: Instant,
) -> TestResult {
    let second = room.teams().0[1];
    let places = [(LEADER, room.pad(0)?), (second, room.pad(1)?)];
    stage(clients, team, &places).await?;
    let from = entered.elapsed().as_secs();
    let (seen, _) = pull(world, room, team, LEADER).await?;
    let to = entered.elapsed().as_secs();
    refused(team, &seen, &places, &[])?;
    // The clocks differ by the two seconds of watching after each pull and by rounding.
    let left = (room.cooldown_s.saturating_sub(to + 1)..=room.cooldown_s.saturating_sub(from) + 4)
        .map(time_in_words)
        .collect::<Vec<_>>();
    let name = room.name.to_lowercase();
    let mut wrong = Vec::new();
    for (player, start) in [
        (LEADER, "You have to wait"),
        (LEADER, "A member in your team has to wait"),
        (second, "You have to wait"),
    ] {
        let texts = &seen.get(player).ok_or("no record of this player")?.texts;
        let shown = left.iter().any(|time| {
            let want = format!("{start} {time} to face {name} again!");
            texts
                .iter()
                .any(|(kind, text)| kind == "advance" && *text == want)
        });
        if !shown {
            wrong.push(format!(
                "player {player} expected \"{start} <{:?} to {:?}> to face {name} again!\", saw \
                 {texts:?}",
                left.first(),
                left.last()
            ));
        }
    }
    for (_, pad) in places {
        if !poff_at(&seen[LEADER], pad) {
            wrong.push(format!(
                "expected smoke (3) on {pad:?}, saw {:?}",
                seen[LEADER].effects
            ));
        }
    }
    require(wrong.is_empty(), wrong)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_room_row_parses() -> TestResult {
        let all = rooms()?;
        assert_eq!(all.len(), 48);
        for room in &all {
            assert!(room.pads.len() >= 3, "{}", room.key);
            assert_eq!(room.pads.len(), room.arrivals.len(), "{}", room.key);
            assert!(!room.pads.contains(&room.lever), "{}", room.key);
        }
        Ok(())
    }

    #[test]
    fn waits_read_as_in_crystal() {
        assert_eq!(time_in_words(1), "1 second");
        assert_eq!(time_in_words(3_600), "1 hour");
        assert_eq!(time_in_words(3_661), "1 hour, 1 minute, 1 second");
        assert_eq!(time_in_words(71_999), "19 hours, 59 minutes, 59 seconds");
    }
}
