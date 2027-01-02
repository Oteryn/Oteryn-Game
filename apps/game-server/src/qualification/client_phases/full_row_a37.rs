//! A37: quest situations. `OTERYN_E2E_ROW_PART` 0 (default): lever gates, rooms entered again
//! after a break, missions with several objects, rewards, two players, the party, the turtles.
//! Part 1 (`full_row_a37_more.rs`): the quest log and tracker texts, and the ways back.
//! `OTERYN_E2E_A37_BATCH=start:len` selects cases of the part. Crystal tree 201189f8; positions
//! in the tables are Crystal's, whose surface is 7.
use super::*;
use full_row_a17::{Steps, require};
use full_row_a36::scene::{self, Progress, Scene};
use oteryn_dev_client::{DevClientSession, SessionEvent};
use seen::{Cue, Seen};

#[path = "full_row_a37_more.rs"]
mod more;

const ROW: &str = "A37.full";
const BATCH: &str = "OTERYN_E2E_A37_BATCH";
const BATCH_DEFAULT: (usize, usize) = (0, 60);
const ROW_TIME: Duration = Duration::from_secs(50 * 60);
const TALL: usize = 0;
const SMALL: usize = 1;
const SECOND: usize = 2;
const LEVER: u16 = 2772;
const PULLED: u16 = 2773;

type Spot = (u16, u16, i8);
type Values = &'static [(&'static str, i64)];

fn spot((x, y, floor): Spot) -> TilePos {
    TilePos {
        x,
        y,
        floor: -floor,
    }
}

const TOMBS: &str = "oteryn:quest.the_ancient_tombs_quest";
const TOMB_TRACKS: &str = "oteryn:quest-progress/quest/u7_4/the_ancient_tombs/";

struct Gate {
    name: &'static str,
    crystal: &'static str,
    entry: Spot,
    landing: Spot,
    levers: &'static [Spot],
    /// Crystal opens once this many levers are down (its counter starts at -1).
    crystal_opens: Option<usize>,
}

// Levers: actions_active_teleport_switches.lua:40, one pull each, back after 20 minutes (:50).
const GATES: &[Gate] = &[
    Gate {
        name: "diprath",
        crystal: "the_ancient_tombs/movements_enter_diprath_teleport_switche_done.lua:8",
        entry: (33088, 32514, 13),
        landing: (33083, 32568, 14),
        levers: &[
            (33006, 32563, 13),
            (33027, 32530, 13),
            (33028, 32588, 13),
            (33036, 32507, 13),
            (33055, 32487, 13),
            (33077, 32507, 13),
            (33089, 32514, 13),
            (33104, 32514, 13),
            (33123, 32599, 13),
            (33130, 32489, 13),
            (33147, 32524, 13),
        ],
        crystal_opens: Some(8),
    },
    Gate {
        name: "ashmunrah",
        // Crystal counts for the world and reads the player's storage: its gate never opens.
        crystal: "the_ancient_tombs/movements_enter_ashmunrah_teleport_switche_done.lua:9",
        entry: (33182, 32884, 11),
        landing: (33198, 32885, 11),
        levers: &[
            (33175, 32884, 11),
            (33176, 32880, 11),
            (33176, 32889, 11),
            (33181, 32889, 11),
            (33182, 32880, 11),
            (33183, 32884, 11),
        ],
        crystal_opens: None,
    },
    Gate {
        name: "thalas",
        // The counter reaches 7 with all eight levers, and Crystal asks for 8.
        crystal: "the_ancient_tombs/movements_enter_thalas_teleport_switches_done.lua:7",
        entry: (33381, 32786, 14),
        landing: (33367, 32805, 14),
        levers: &[
            (33305, 32734, 14),
            (33320, 32682, 14),
            (33338, 32702, 14),
            (33349, 32680, 14),
            (33357, 32749, 14),
            (33358, 32701, 14),
            (33368, 32763, 14),
            (33382, 32786, 14),
        ],
        crystal_opens: None,
    },
];

struct Room {
    name: &'static str,
    crystal: &'static str,
    entry: Spot,
    landing: Spot,
    seeds: Values,
}

const STARTED: Values = &[("default_start", 1)];

const ROOMS: &[Room] = &[
    Room {
        name: "mahrdis",
        // The entry sets the value to 2 and refuses every value but 1, so Crystal itself
        // refuses the second entry. The requirement is that a player can come back.
        crystal: "the_ancient_tombs/movements_enter_mahrdis_room.lua:10",
        entry: (33183, 32757, 15),
        landing: (33190, 32947, 15),
        seeds: &[("default_start", 1), ("mahrdis_treasure", 1)],
    },
    Room {
        name: "morguthis",
        crystal: "the_ancient_tombs/movements_enter_morguthis_room.lua:10",
        entry: (33258, 32707, 13),
        landing: (33259, 32707, 13),
        seeds: STARTED,
    },
    Room {
        name: "omruc-first",
        crystal: "the_ancient_tombs/movements_enter_omruc_specific.lua:10",
        entry: (33205, 32956, 14),
        landing: (33205, 32955, 14),
        seeds: STARTED,
    },
    Room {
        name: "omruc",
        crystal: "the_ancient_tombs/movements_enter_omruc_room.lua:10",
        entry: (33206, 33002, 14),
        landing: (33207, 33002, 14),
        seeds: STARTED,
    },
    Room {
        name: "rahemos-levers",
        crystal: "the_ancient_tombs/movements_enter_rahemos_levers.lua:10",
        entry: (33122, 32760, 14),
        landing: (33124, 32760, 14),
        seeds: STARTED,
    },
    Room {
        name: "rahemos",
        crystal: "the_ancient_tombs/movements_enter_rahemos_room.lua:10",
        entry: (33085, 32781, 14),
        landing: (33086, 32781, 14),
        seeds: STARTED,
    },
    Room {
        name: "vashresamun-first",
        crystal: "the_ancient_tombs/movements_enter_vashresamun_specific.lua:10",
        entry: (33194, 32666, 15),
        landing: (33194, 32665, 15),
        seeds: STARTED,
    },
    Room {
        name: "vashresamun",
        crystal: "the_ancient_tombs/movements_enter_vashresamun_room.lua:10",
        entry: (33128, 32657, 15),
        landing: (33129, 32657, 15),
        seeds: STARTED,
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Break {
    Logout,
    Death,
    Leave,
}

/// One object of a mission, its text, and the progress right after it.
struct Part {
    at: Spot,
    object: [u16; 3],
    text: Option<&'static str>,
    after: Values,
}

struct Mission {
    name: &'static str,
    crystal: &'static str,
    quest: &'static str,
    prefix: &'static str,
    tool: u32,
    seeds: Values,
    parts: &'static [Part],
}

const ICE: &str = "oteryn:quest.the_ice_islands_quest";
const ICE_TRACKS: &str = "oteryn:quest-progress/quest/u8_0/the_ice_islands/";
const SEAL_TEXT: Option<&str> = Some("You painted a baby seal.");
const WRONG_NOTE: Option<&str> =
    Some("You played it wrong, now you must begin with the first again!");

const MISSIONS: &[Mission] = &[
    // The counter is unset (-1) before the first seal, so it is 2 with the third one; the log
    // (data-global/lib/core/quests.lua:3209) asks for three seals too.
    Mission {
        name: "three-seals",
        crystal: "the_ice_islands_quest/actions_paint.lua:16-20",
        quest: ICE,
        prefix: ICE_TRACKS,
        tool: 7253,
        seeds: &[("questline", 8), ("mission04", 1)],
        parts: &[
            Part {
                at: (32002, 31147, 7),
                object: [7178, 0, 0],
                text: SEAL_TEXT,
                after: &[("questline", 8), ("mission04", 1)],
            },
            Part {
                at: (32003, 31148, 7),
                object: [7178, 0, 0],
                text: SEAL_TEXT,
                after: &[("questline", 8), ("mission04", 1)],
            },
            Part {
                at: (32006, 31113, 7),
                object: [7178, 0, 0],
                text: SEAL_TEXT,
                after: &[("questline", 9), ("mission04", 2)],
            },
        ],
    },
    Mission {
        name: "five-instruments",
        crystal: "the_ancient_tombs/actions_ruins_instruments.lua:28-41",
        quest: TOMBS,
        prefix: TOMB_TRACKS,
        tool: 0,
        seeds: &[("default_start", 1), ("vashresamuns_treasure", 1)],
        parts: &[
            Part {
                at: (33188, 32660, 15),
                object: [3255, 12106, 0],
                text: None,
                after: &[("vashresamun_instruments", 1), ("vashresamuns_door", 0)],
            },
            Part {
                at: (33190, 32669, 15),
                object: [3261, 12106, 0],
                text: None,
                after: &[("vashresamun_instruments", 2), ("vashresamuns_door", 0)],
            },
            Part {
                at: (33190, 32660, 15),
                object: [3258, 12106, 0],
                text: None,
                after: &[("vashresamun_instruments", 3), ("vashresamuns_door", 0)],
            },
            Part {
                at: (33189, 32669, 15),
                object: [3260, 12106, 0],
                text: None,
                after: &[
                    ("vashresamun_instruments", 4),
                    ("vashresamuns_door", 0),
                    ("vashresamuns_treasure", 1),
                ],
            },
            Part {
                at: (33191, 32669, 15),
                object: [3257, 12106, 0],
                text: Some("You played them in the correct order and got access through the door!"),
                after: &[
                    ("vashresamun_instruments", 5),
                    ("vashresamuns_door", 1),
                    ("vashresamuns_treasure", 2),
                ],
            },
        ],
    },
    Mission {
        name: "last-instrument-alone",
        crystal: "the_ancient_tombs/actions_ruins_instruments.lua:42-45",
        quest: TOMBS,
        prefix: TOMB_TRACKS,
        tool: 0,
        seeds: &[("vashresamun_instruments", 3)],
        parts: &[Part {
            at: (33191, 32669, 15),
            object: [3257, 12106, 0],
            text: WRONG_NOTE,
            after: &[("vashresamun_instruments", 0), ("vashresamuns_door", 0)],
        }],
    },
    // The count alone does not finish the mission: the eggs go to Morla.
    Mission {
        name: "ten-eggs",
        crystal: "targuna/actions_tortoise_eggs.lua:58-84",
        quest: "oteryn:quest.targuna_quest",
        prefix: "oteryn:quest-progress/crystalserver/quest/u15_24/targuna/long_lost_treasure/",
        tool: 0,
        seeds: &[("mission", 2), ("tortoise_egg_count", 8)],
        parts: &[
            Part {
                at: (33515, 32691, 8),
                object: [EGG, 0, 0],
                text: Some("You rescued a turtle egg. (9/10)"),
                after: &[("mission", 2), ("tortoise_egg_count", 9)],
            },
            Part {
                at: (33508, 32695, 8),
                object: [EGG, 0, 0],
                text: Some("You rescued a turtle egg. (10/10)"),
                after: &[("mission", 2), ("tortoise_egg_count", 10)],
            },
            Part {
                at: (33522, 32695, 8),
                object: [EGG, 0, 0],
                text: Some("You have already rescued enough turtle eggs. Bring them to Morla!"),
                after: &[("mission", 2), ("tortoise_egg_count", 10)],
            },
        ],
    },
];

/// The id of the eggs in the map of this game; Crystal's script places 5678 on the same tiles.
const EGG: u16 = 53140;

struct Reward {
    name: &'static str,
    crystal: &'static str,
    at: Spot,
    object: [u16; 3],
    item: u32,
    quest: &'static str,
    prefix: &'static str,
    seeds: Values,
    claim: &'static str,
    found: &'static str,
    empty: &'static str,
    /// The refusal without a place for the reward; `None` where Crystal lays it on the ground.
    full: Option<[&'static str; 2]>,
}

const NO_PLACE: Option<[&str; 2]> = Some([
    "but you have no room to take it.",
    "oz. You have no capacity.",
]);

const fn sarcophagus(name: &'static str, at: Spot, item: u32, claim: &'static str) -> Reward {
    Reward {
        name,
        crystal: "data-global/scripts/actions/other/others/quest_system1.lua:67,145-155,186",
        at,
        object: [1994, 2000, 0],
        item,
        quest: TOMBS,
        prefix: TOMB_TRACKS,
        seeds: &[],
        claim,
        found: "You have found ",
        empty: "The sarcophagus is empty.",
        full: NO_PLACE,
    }
}

const REWARDS: &[Reward] = &[
    sarcophagus(
        "mahrdis-sarcophagus",
        (33126, 32589, 15),
        3222,
        "mahrdis_sarcophagus_claim",
    ),
    sarcophagus(
        "thalas-sarcophagus",
        (33174, 32932, 15),
        3223,
        "thalas_sarcophagus_claim",
    ),
    sarcophagus(
        "morguthis-sarcophagus",
        (33182, 32712, 14),
        3224,
        "morguthis_sarcophagus_claim",
    ),
    sarcophagus(
        "vashresamun-sarcophagus",
        (33186, 33010, 14),
        3225,
        "vashresamun_sarcophagus_claim",
    ),
    sarcophagus(
        "dipthrah-sarcophagus",
        (33349, 32825, 14),
        3226,
        "dipthrah_sarcophagus_claim",
    ),
    sarcophagus(
        "rahemos-sarcophagus",
        (33041, 32772, 14),
        3227,
        "rahemos_sarcophagus_claim",
    ),
    sarcophagus(
        "omruc-sarcophagus",
        (33145, 32663, 15),
        3228,
        "omruc_sarcophagus_claim",
    ),
    POSTHORN,
    Reward {
        name: "targuna-treasure",
        crystal: "targuna/actions_treasure_chest.lua:12-38",
        at: (31944, 31924, 8),
        object: [53160, 0, 0],
        item: 53074,
        quest: "oteryn:quest.targuna_quest",
        prefix: "oteryn:quest-progress/crystalserver/quest/u15_24/targuna/long_lost_treasure/",
        seeds: &[("mission", 4)],
        claim: "treasure_chest",
        found: "You have found an adventurer backpack.",
        empty: "The chest is empty.",
        full: None,
    },
    Reward {
        name: "inquisition-chest",
        crystal: "the_inquisition_quest/actions_rewards.lua:16-30",
        at: (32330, 32245, 9),
        object: [2472, 0, 1300],
        item: 8062,
        quest: "oteryn:quest.the_inquisition_quest",
        prefix: "oteryn:quest-progress/quest/u8_2/the_inquisition_quest/",
        seeds: &[("questline", 24)],
        claim: "reward",
        found: "You have found ",
        empty: "The chest is empty.",
        full: None,
    },
];

const POSTHORN: Reward = Reward {
    name: "waldos-posthorn",
    crystal: "the_postman_missions_quest/actions_waldos_posthorn.lua:3-9",
    at: (32514, 32248, 8),
    object: [4240, 0, 3118],
    item: 3219,
    quest: "oteryn:quest.the_postman_missions_quest",
    prefix: "oteryn:quest-progress/quest/u7_24/the_postman_missions/",
    seeds: &[("mission08", 1)],
    claim: "mission08",
    found: "You found Waldo's posthorn.",
    empty: "The dead human is empty.",
    full: None,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trial {
    Once,
    FullBackpack,
    LowCapacity,
}

/// turtles.lua:1-10: where the eight turtles put the player, all on a turtle's back. Unique id
/// 3206 leads to Laguna, 3207 back from it; which back belongs to which id is map data.
const TURTLES: &[Spot] = &[
    (32359, 32901, 7),
    (32340, 32538, 7),
    (32472, 32869, 7),
    (32415, 32916, 7),
    (32490, 32979, 7),
    (32440, 32971, 7),
    (32527, 32951, 7),
    (32523, 32923, 7),
];

enum Act {
    Gate(&'static Gate),
    Room(&'static Room, Break),
    Mission(&'static Mission),
    Reward(&'static Reward, Trial),
    SameReward,
    SameRoom,
    SameEgg,
    Party,
    PartyWithoutSharing,
    Turtle(Spot),
    Tracker,
}

struct Case {
    name: &'static str,
    act: Act,
}

fn cases() -> Vec<Case> {
    let mut cases = Vec::new();
    let mut add = |name: String, act: Act| {
        cases.push(Case {
            name: Box::leak(name.into_boxed_str()),
            act,
        });
    };
    for gate in GATES {
        add(format!("gate/{}", gate.name), Act::Gate(gate));
    }
    for how in [Break::Logout, Break::Death, Break::Leave] {
        for room in ROOMS {
            add(format!("room/{}/{how:?}", room.name), Act::Room(room, how));
        }
    }
    for mission in MISSIONS {
        add(format!("mission/{}", mission.name), Act::Mission(mission));
    }
    add("tracker/three-seals".into(), Act::Tracker);
    add("pair/same-reward".into(), Act::SameReward);
    add("pair/same-room".into(), Act::SameRoom);
    add("pair/same-egg".into(), Act::SameEgg);
    add("party/nomad-with-shared-experience".into(), Act::Party);
    add(
        "party/nomad-without-shared-experience".into(),
        Act::PartyWithoutSharing,
    );
    for (index, &at) in TURTLES.iter().enumerate() {
        add(format!("way/turtle-{index}"), Act::Turtle(at));
    }
    for trial in [Trial::Once, Trial::FullBackpack, Trial::LowCapacity] {
        for reward in REWARDS {
            add(
                format!("reward/{}/{trial:?}", reward.name),
                Act::Reward(reward, trial),
            );
        }
    }
    cases
}

fn batch(value: Option<&str>) -> TestResult<(usize, usize)> {
    let Some(text) = value else {
        return Ok(BATCH_DEFAULT);
    };
    text.split_once(':')
        .and_then(|(start, len)| Some((start.parse().ok()?, len.parse().ok()?)))
        .filter(|&(_, len)| len > 0)
        .ok_or_else(|| format!("{BATCH}: expected start:len, seen {text:?}").into())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A37");
    Box::pin(journey(&mut steps, clients)).await;
    steps.finish("a37");
}

async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let Some((situations, (start, len))) = steps
        .check("selection", 5, async {
            let situations = match std::env::var("OTERYN_E2E_ROW_PART").as_deref() {
                Ok("0") | Err(std::env::VarError::NotPresent) => true,
                Ok("1") => false,
                other => return Err(format!("expected part 0 or 1, seen {other:?}").into()),
            };
            Ok((situations, batch(std::env::var(BATCH).ok().as_deref())?))
        })
        .await
    else {
        return;
    };
    let Some((accounts, characters)) = steps
        .check("characters", 60, async {
            character_prep::dedicated_slots(
                clients,
                &[
                    (TALL, "NODE_BOOT_P01_ACCOUNT"),
                    (SMALL, "NODE_BOOT_P02_ACCOUNT"),
                    (SECOND, "NODE_BOOT_C19B_PALADIN_ACCOUNT"),
                ],
            )
            .await
        })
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
        ROW,
        "a level 1000 and a level 8 knight, a level 1000 paladin, Premium, quest progress, tools, \
         a start beside the quest object, a creature called beside the player",
        "play one situation of each quest without the steps before it",
    );
    let Some(world) = steps.check("map", 90, async { scene::load(clients) }).await else {
        return;
    };
    let scene = Scene {
        clients,
        world,
        row: ROW,
    };
    let builds: &[(&'static str, usize, u32, &'static str)] = &[
        ("tall-build", TALL, 1000, "sweep-knight"),
        ("small-build", SMALL, 8, "knight-level8"),
        ("second-build", SECOND, 1000, "sweep-paladin"),
    ];
    for &(name, index, level, profile) in builds {
        let built = steps.check(name, 120, async {
            character_prep::prepare_build(clients, index, level, profile).await?;
            wait_character_released(clients, index).await?;
            // The stack boots both knight accounts with Premium; the fixture refuses them.
            if index != SECOND {
                return Ok(());
            }
            let mut client = connect_character(clients, 0xa5, index).await?;
            let premium = character_prep::grant_premium(&client).await;
            harness_support::seed_logout(&mut client).await?;
            premium
        });
        if built.await.is_none() {
            return;
        }
    }
    if !situations {
        Box::pin(more::run(steps, &scene, (start, len), started)).await;
        return;
    }
    let all = cases();
    evidence(&format!("a37 cases={} batch={start}:{len}", all.len()));
    for case in all.iter().skip(start).take(len) {
        if started.elapsed() > ROW_TIME {
            steps.blocked(&[case.name], "the row time ended; start a batch here");
            continue;
        }
        let name = case.name;
        match case.act {
            Act::Gate(gate) => Box::pin(play_gate(steps, &scene, name, gate)).await,
            Act::Room(room, how) => {
                let played = Box::pin(play_room(&scene, room, how));
                steps.check(name, 300, played).await;
            }
            Act::Mission(mission) => {
                let played = Box::pin(play_mission(&scene, mission));
                steps.check(name, 300, played).await;
            }
            Act::Reward(reward, trial) => {
                let played = Box::pin(play_reward(&scene, reward, trial));
                steps.check(name, 360, played).await;
            }
            Act::SameReward => {
                steps.check(name, 180, Box::pin(same_reward(&scene))).await;
            }
            Act::SameRoom => {
                steps.check(name, 240, Box::pin(same_room(&scene))).await;
            }
            Act::SameEgg => {
                steps.check(name, 240, Box::pin(same_egg(&scene))).await;
            }
            Act::Party => {
                let played = Box::pin(party_quest(&scene, true));
                steps.check(name, 300, played).await;
            }
            Act::PartyWithoutSharing => {
                let played = Box::pin(party_quest(&scene, false));
                steps.check(name, 300, played).await;
            }
            Act::Turtle(at) => {
                steps.check(name, 240, Box::pin(turtle(&scene, at))).await;
            }
            Act::Tracker => {
                let played = Box::pin(more::tracked_steps(&scene));
                steps.check(name, 300, played).await;
            }
        }
    }
}

fn progress(quest: &str, prefix: &str, values: Values) -> Vec<Progress> {
    values
        .iter()
        .map(|(track, value)| Progress {
            quest: quest.to_owned(),
            track: format!("{prefix}{track}"),
            value: *value,
        })
        .collect()
}

/// One session of the character: logs in, acts, and logs out also after a failure.
async fn visit<T>(
    scene: &Scene<'_, '_>,
    index: usize,
    start: TilePos,
    items: &[(u32, u32)],
    act: impl AsyncFnOnce(&mut DevClientSession) -> TestResult<T>,
) -> TestResult<T> {
    let mut client = scene.enter(index, start, items).await?;
    creature_sweep::clear_creatures(&client).await.ok();
    let result = act(&mut client).await;
    let left = scene.leave(&mut client).await;
    let value = result?;
    left?;
    Ok(value)
}

/// Waits until the stored progress has these values. A missing track counts as 0, its start.
async fn await_values(
    scene: &Scene<'_, '_>,
    client: &mut DevClientSession,
    index: usize,
    prefix: &str,
    values: Values,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    loop {
        let tracks = scene.tracks(index).await?;
        let wrong: Vec<_> = values
            .iter()
            .map(|(track, value)| {
                let seen = tracks.get(&format!("{prefix}{track}")).copied();
                (*track, *value, seen.unwrap_or(0))
            })
            .filter(|(_, value, seen)| value != seen)
            .collect();
        if wrong.is_empty() {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("progress (track, expected, seen) {wrong:?} in {tracks:?}").into());
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    }
}

fn said(seen: &Seen, words: &str) -> bool {
    seen.texts.iter().any(|(_, text)| text.contains(words))
}

fn near(at: TilePos, other: TilePos, range: u16) -> bool {
    full_row_a17::within(at, other, range)
}

/// Steps onto an entry and returns where the player ends.
async fn through(
    scene: &Scene<'_, '_>,
    client: &mut DevClientSession,
    entry: TilePos,
) -> TestResult<TilePos> {
    scene.come_beside(client, entry, true).await?;
    scene::step_onto(client, entry).await?;
    client.service_liveness(Duration::from_millis(1200)).await?;
    client.take_events();
    tile(client.world_spatial().actor_position)
}

async fn try_gate(scene: &Scene<'_, '_>, gate: &Gate) -> TestResult<TilePos> {
    let entry = spot(gate.entry);
    let start = scene::approach(scene.world, entry, true)?;
    visit(scene, TALL, start, &[], async |client| {
        through(scene, client, entry).await
    })
    .await
}

async fn pull(scene: &Scene<'_, '_>, at: Spot) -> TestResult {
    let at = spot(at);
    let lever = scene::find(scene.world, at, [LEVER, 0, 0])?;
    let start = scene::approach(scene.world, at, false)?;
    visit(scene, TALL, start, &[], async |client| {
        scene.come_beside(client, at, false).await?;
        let mut seen = Seen::start(client);
        let answer = scene::use_object(client, scene.world, lever, 0, &mut seen).await?;
        seen.watch(client, Duration::from_millis(600)).await?;
        let stack = scene::shown(client, at).unwrap_or_default();
        require(
            stack.contains(&PULLED),
            (
                "expected the pulled lever 2773",
                at,
                "seen",
                stack,
                answer,
                seen,
            ),
        )
    })
    .await
}

/// The gate is tried without a lever, one before Crystal's count, one before the last lever, and
/// with all of them.
async fn play_gate(
    steps: &mut Steps,
    scene: &Scene<'_, '_>,
    name: &'static str,
    gate: &'static Gate,
) {
    let all = gate.levers.len();
    let shut_at: std::collections::BTreeSet<usize> = [Some(0), gate.crystal_opens, Some(all)]
        .into_iter()
        .flatten()
        .map(|levers| levers.saturating_sub(1))
        .chain([0])
        .collect();
    let label =
        |what: String| -> &'static str { Box::leak(format!("{name}/{what}").into_boxed_str()) };
    let (entry, landing) = (spot(gate.entry), spot(gate.landing));
    if steps
        .check(
            label("progress".into()),
            60,
            scene.reset(TALL, &progress(TOMBS, TOMB_TRACKS, STARTED)),
        )
        .await
        .is_none()
    {
        return;
    }
    let mut lost = 0;
    for levers in 0..=all {
        if shut_at.contains(&levers) || levers == all {
            let open = levers == all;
            let what = format!(
                "{}-with-{levers}-of-{all}",
                if open { "open" } else { "shut" }
            );
            steps
                .check(label(what), 90, async {
                    let landed = try_gate(scene, gate).await?;
                    let right = if open {
                        landed == landing
                    } else {
                        near(landed, entry, 2)
                    };
                    if right {
                        return Ok(());
                    }
                    let want = if open { landing } else { entry };
                    Err(format!(
                        "{levers} of {all} levers down ({lost} failed): expected the player at {want:?}, seen {landed:?}; Crystal {} opens at {:?}",
                        gate.crystal, gate.crystal_opens
                    )
                    .into())
                })
                .await;
        }
        if let Some(&at) = gate.levers.get(levers) {
            let pulled = steps.check(label(format!("lever-{levers}")), 90, pull(scene, at));
            lost += usize::from(pulled.await.is_none());
        }
    }
}

/// A demon kills the small knight; the session goes on at the temple.
async fn die(scene: &Scene<'_, '_>, client: &mut DevClientSession) -> TestResult {
    full_row_p05::spawn_beside(client, scene.world, "oteryn:creature.demon", ROW).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    let mut dead = false;
    loop {
        client.service_liveness(Duration::from_millis(100)).await?;
        dead |= client.take_events().iter().any(|event| {
            matches!(event, SessionEvent::ActorVitals(delta)
                if delta.value.health == 0 || delta.value.death_occurrence_id.is_some())
        });
        let whole = client
            .actor_vitals()
            .is_some_and(|vitals| vitals.health > 0 && vitals.health == vitals.max_health);
        if dead && whole {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "PREREQUISITE expected a death and a new life within 90 s, dead={dead}, seen {:?}",
                client.actor_vitals()
            )
            .into());
        }
    }
}

async fn play_room(scene: &Scene<'_, '_>, room: &Room, how: Break) -> TestResult {
    let (entry, landing) = (spot(room.entry), spot(room.landing));
    // The demon has to win in time.
    let index = if how == Break::Death { SMALL } else { TALL };
    let start = scene::approach(scene.world, entry, true)?;
    scene
        .reset(index, &progress(TOMBS, TOMB_TRACKS, room.seeds))
        .await?;
    let mut client = scene.enter(index, start, &[]).await?;
    let first: TestResult<BTreeMap<String, i64>> = async {
        let landed = through(scene, &mut client, entry).await?;
        if landed != landing {
            return Err(format!(
                "first entry at {entry:?}: expected {landing:?} ({}), seen {landed:?}",
                room.crystal
            )
            .into());
        }
        let held = scene.tracks(index).await?;
        if how == Break::Death {
            die(scene, &mut client).await?;
            let now = tile(client.world_spatial().actor_position)?;
            if near(now, landing, 10) {
                return Err(format!("expected the temple after the death, seen {now:?}").into());
            }
        }
        Ok(held)
    }
    .await;
    let left = scene.leave(&mut client).await;
    let last = tile(client.world_spatial().actor_position)?;
    drop(client);
    let held = first?;
    left?;
    if how == Break::Logout {
        // The player comes back where the session ended.
        wait_character_released(scene.clients, index).await?;
        let mut again = connect_character(scene.clients, 0xa6, index).await?;
        let here = tile(again.world_spatial().actor_position);
        scene.leave(&mut again).await?;
        let here = here?;
        if here != last {
            return Err(format!("after the login expected {last:?}, seen {here:?}").into());
        }
    }
    let kept = scene.tracks(index).await?;
    if kept != held {
        return Err(
            format!("{how:?} changed the progress: expected {held:?}, seen {kept:?}").into(),
        );
    }
    visit(scene, index, start, &[], async |client| {
        let landed = through(scene, client, entry).await?;
        if landed == landing {
            return Ok(());
        }
        Err(format!(
            "entry after {how:?}: expected {landing:?} again, seen {landed:?} with {kept:?} (Crystal {})",
            room.crystal
        )
        .into())
    })
    .await
}

async fn play_mission(scene: &Scene<'_, '_>, mission: &Mission) -> TestResult {
    scene
        .reset(
            TALL,
            &progress(mission.quest, mission.prefix, mission.seeds),
        )
        .await?;
    for (step, part) in mission.parts.iter().enumerate() {
        play_part(scene, mission, step, part)
            .await
            .map_err(|error| {
                format!(
                    "object {} of {} at {:?} ({}): {error}",
                    step + 1,
                    mission.parts.len(),
                    part.at,
                    mission.crystal
                )
            })?;
    }
    Ok(())
}

async fn play_part(
    scene: &Scene<'_, '_>,
    mission: &Mission,
    step: usize,
    part: &Part,
) -> TestResult {
    let at = spot(part.at);
    let object = scene::find(scene.world, at, part.object)?;
    let start = scene::approach(scene.world, at, false)?;
    // The tool stays in the bag between the objects.
    let tool = [(mission.tool, 1)];
    let items: &[(u32, u32)] = if step == 0 && mission.tool != 0 {
        &tool[..]
    } else {
        &[]
    };
    visit(scene, TALL, start, items, async |client| {
        scene.come_beside(client, at, false).await?;
        let mut seen = Seen::start(client);
        let answer =
            scene::use_object(client, scene.world, object, mission.tool, &mut seen).await?;
        let values = await_values(scene, client, TALL, mission.prefix, part.after).await;
        let text: Vec<Cue> = part
            .text
            .iter()
            .map(|text| Cue::Text((*text).to_owned()))
            .collect();
        let shown = seen.require(client, Duration::from_secs(2), &text).await;
        values.map_err(|error| format!("answer {answer}: {error}"))?;
        shown
    })
    .await
}

fn held(client: &DevClientSession, item: u32) -> TestResult<u64> {
    let reference = provisioning::item_reference(&provisioning::item_index()?, item)?.get();
    Ok(scene::carried(client)?
        .get(&reference)
        .copied()
        .unwrap_or(0))
}

/// The free capacity in hundredths of an ounce.
async fn free_capacity(client: &mut DevClientSession) -> TestResult<u32> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        for event in client.take_events() {
            if let SessionEvent::InventoryCapacity(delta) = event {
                return Ok(delta.value.free);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("PREREQUISITE expected the capacity within 30 s, seen none".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

/// Plates, ropes and coins until less than one ounce is free.
async fn load_down(scene: &Scene<'_, '_>, start: TilePos) -> TestResult {
    const PLATE: (u32, u32) = (3357, 12_000);
    const ROPE: (u32, u32) = (3003, 1_800);
    const COIN: (u32, u32) = (3031, 10);
    let mut free = visit(scene, SMALL, start, &[], free_capacity).await?;
    for _ in 0..4 {
        if free < 100 {
            return Ok(());
        }
        let plates = free / PLATE.1;
        let rest = free % PLATE.1;
        let ropes = rest / ROPE.1;
        let coins = (rest % ROPE.1 / COIN.1).min(90);
        let items: Vec<(u32, u32)> = [(ROPE.0, ropes), (COIN.0, coins), (PLATE.0, plates)]
            .into_iter()
            .filter(|&(_, count)| count > 0)
            .collect();
        free = visit(scene, SMALL, start, &items, free_capacity).await?;
    }
    if free < 100 {
        return Ok(());
    }
    Err(format!("PREREQUISITE expected less than 1 oz free, seen {free} hundredths").into())
}

async fn play_reward(scene: &Scene<'_, '_>, reward: &Reward, trial: Trial) -> TestResult {
    let at = spot(reward.at);
    let object = scene::find(scene.world, at, reward.object)?;
    let start = scene::approach(scene.world, at, false)?;
    let claim = format!("{}{}", reward.prefix, reward.claim);
    scene
        .reset(SMALL, &progress(reward.quest, reward.prefix, reward.seeds))
        .await?;
    let before = scene.tracks(SMALL).await?;
    let stock: &[(u32, u32)] = match trial {
        Trial::Once => &[],
        // A rope does not stack and the backpack has 20 slots.
        Trial::FullBackpack => &[(3003, 20)],
        Trial::LowCapacity => {
            load_down(scene, start).await?;
            &[]
        }
    };
    visit(scene, SMALL, start, stock, async |client| {
        scene.come_beside(client, at, false).await?;
        if trial == Trial::FullBackpack {
            let slots = client.inventory().map_or(0, |bags| bags.entries.len());
            require(
                slots >= 20,
                ("PREREQUISITE expected 20 used slots, seen", slots),
            )?;
        }
        let had = held(client, reward.item)?;
        let mut seen = Seen::start(client);
        let answer = scene::use_object(client, scene.world, object, 0, &mut seen).await?;
        seen.watch(client, Duration::from_millis(1500)).await?;
        let gained = held(client, reward.item)?.saturating_sub(had);
        let taken = scene.tracks(SMALL).await? != before;
        let here = tile(client.world_spatial().actor_position)?;
        let on_ground = (here.x.saturating_sub(1)..=here.x + 1)
            .flat_map(|x| (here.y.saturating_sub(1)..=here.y + 1).map(move |y| (x, y)))
            .any(|(x, y)| {
                let floor = here.floor;
                scene::shown(client, TilePos { x, y, floor })
                    .is_some_and(|stack| stack.iter().any(|&id| u32::from(id) == reward.item))
            });
        let picture = format!(
            "answer {answer}, {gained} x item {} gained, on the ground {on_ground}, progress changed {taken}, {seen:?}; Crystal {}",
            reward.item, reward.crystal
        );
        if trial == Trial::Once {
            if gained != 1 || !taken || !said(&seen, reward.found) {
                return Err(
                    format!("expected 1 and the text {:?}: {picture}", reward.found).into(),
                );
            }
            return again(scene, client, reward, object).await;
        }
        let received = (gained == 1 || on_ground) && taken;
        let refused = gained == 0 && !on_ground && !taken;
        if !received && !refused {
            return Err(format!("the reward was lost or came for nothing: {picture}").into());
        }
        match reward.full {
            // Without a free hand or slot Crystal refuses and keeps the claim open.
            Some(words) => {
                let words = words[usize::from(trial == Trial::LowCapacity)];
                if !refused || !said(&seen, words) {
                    return Err(format!("expected a refusal with {words:?}: {picture}").into());
                }
            }
            None => {
                if !received || !said(&seen, reward.found) {
                    return Err(format!(
                        "expected the reward in the bag or on the ground and {:?}: {picture}",
                        reward.found
                    )
                    .into());
                }
            }
        }
        Ok(())
    })
    .await?;
    if trial != Trial::Once {
        return Ok(());
    }
    let stored = scene.tracks(SMALL).await?.get(&claim).copied();
    require(
        stored.is_some_and(|value| value > 0),
        ("expected a stored claim", &claim, stored),
    )?;
    visit(scene, SMALL, start, &[], async |client| {
        scene.come_beside(client, at, false).await?;
        require(
            held(client, reward.item)? == 1,
            ("expected the reward after the login", reward.item),
        )?;
        again(scene, client, reward, object).await
    })
    .await
}

/// The second use gives nothing and says so.
async fn again(
    scene: &Scene<'_, '_>,
    client: &mut DevClientSession,
    reward: &Reward,
    object: full_row_m08::Object,
) -> TestResult {
    let had = held(client, reward.item)?;
    let mut seen = Seen::start(client);
    let answer = scene::use_object(client, scene.world, object, 0, &mut seen).await?;
    seen.watch(client, Duration::from_millis(1500)).await?;
    let has = held(client, reward.item)?;
    if has == had && said(&seen, reward.empty) {
        return Ok(());
    }
    Err(format!(
        "second use: expected no item and {:?}, answer {answer}, seen {had} -> {has} and {seen:?}; Crystal {}",
        reward.empty, reward.crystal
    )
    .into())
}

/// Logs the second player in near `at`, while the first one waits.
async fn join(
    scene: &Scene<'_, '_>,
    first: &mut DevClientSession,
    at: TilePos,
) -> TestResult<DevClientSession> {
    let taken = tile(first.world_spatial().actor_position)?;
    let free = character_prep::nearby_start(scene.world, at, |tile| {
        tile != taken && tile != at && full_row_a19::plain(scene.world, tile)
    })
    .ok_or_else(|| format!("PREREQUISITE no tile for the second player near {at:?}"))?;
    full_e2ef4::keep_alive(first, scene.enter(SECOND, free, &[])).await
}

/// Both players are in the step: each gets the item and the progress of its own.
async fn same_reward(scene: &Scene<'_, '_>) -> TestResult {
    let reward = &POSTHORN;
    let at = spot(reward.at);
    let object = scene::find(scene.world, at, reward.object)?;
    let start = scene::approach(scene.world, at, false)?;
    for index in [TALL, SECOND] {
        scene
            .reset(index, &progress(reward.quest, reward.prefix, reward.seeds))
            .await?;
    }
    visit(scene, TALL, start, &[], async |first| {
        let mut second = join(scene, first, at).await?;
        let played = async {
            take(scene, first, TALL, reward, object).await?;
            let taken = take(scene, &mut second, SECOND, reward, object);
            full_e2ef4::keep_alive(first, taken).await
        }
        .await;
        let left = full_e2ef4::keep_alive(first, scene.leave(&mut second)).await;
        played?;
        left
    })
    .await
}

async fn take(
    scene: &Scene<'_, '_>,
    client: &mut DevClientSession,
    index: usize,
    reward: &Reward,
    object: full_row_m08::Object,
) -> TestResult {
    scene.come_beside(client, object.at, false).await?;
    let mut seen = Seen::start(client);
    let answer = scene::use_object(client, scene.world, object, 0, &mut seen).await?;
    seen.watch(client, Duration::from_millis(1500)).await?;
    await_values(scene, client, index, reward.prefix, &[("mission08", 2)]).await?;
    let got = held(client, reward.item)?;
    require(
        got == 1 && said(&seen, reward.found),
        ("player", index, "expected 1 item, seen", got, answer, seen),
    )
}

/// Crystal sets no limit on the players of a tomb room.
async fn same_room(scene: &Scene<'_, '_>) -> TestResult {
    let Some(room) = ROOMS.iter().find(|room| room.name == "omruc-first") else {
        return Err("expected the room omruc-first in the table".into());
    };
    let (entry, landing) = (spot(room.entry), spot(room.landing));
    let start = scene::approach(scene.world, entry, true)?;
    for index in [TALL, SECOND] {
        scene
            .reset(index, &progress(TOMBS, TOMB_TRACKS, room.seeds))
            .await?;
    }
    visit(scene, TALL, start, &[], async |first| {
        let mut second = join(scene, first, entry).await?;
        let played = async {
            let one = through(scene, first, entry).await?;
            let two = through(scene, &mut second, entry);
            let two = full_e2ef4::keep_alive(first, two).await?;
            let values: Values = &[("omrucs_treasure", 1)];
            await_values(scene, first, TALL, TOMB_TRACKS, values).await?;
            await_values(scene, &mut second, SECOND, TOMB_TRACKS, values).await?;
            require(
                one == landing && near(two, landing, 1),
                (
                    "expected both players at",
                    landing,
                    "seen",
                    one,
                    two,
                    room.crystal,
                ),
            )
        }
        .await;
        let left = full_e2ef4::keep_alive(first, scene.leave(&mut second)).await;
        played?;
        left
    })
    .await
}

/// The first player takes the egg off the map: the second sees no egg and gets no progress.
async fn same_egg(scene: &Scene<'_, '_>) -> TestResult {
    const PREFIX: &str =
        "oteryn:quest-progress/crystalserver/quest/u15_24/targuna/long_lost_treasure/";
    const QUEST: &str = "oteryn:quest.targuna_quest";
    let at = spot((33490, 32692, 8));
    let object = scene::find(scene.world, at, [EGG, 0, 0])?;
    let start = scene::approach(scene.world, at, false)?;
    for index in [TALL, SECOND] {
        scene
            .reset(index, &progress(QUEST, PREFIX, &[("mission", 2)]))
            .await?;
    }
    visit(scene, TALL, start, &[], async |first| {
        let mut second = join(scene, first, at).await?;
        let played = async {
            scene.come_beside(first, at, false).await?;
            let mut seen = Seen::start(first);
            scene::use_object(first, scene.world, object, 0, &mut seen).await?;
            await_values(scene, first, TALL, PREFIX, &[("tortoise_egg_count", 1)]).await?;
            second.service_liveness(Duration::from_secs(1)).await?;
            let values: Values = &[("tortoise_egg_count", 0)];
            await_values(scene, &mut second, SECOND, PREFIX, values).await?;
            let stack = scene::shown(&mut second, at).unwrap_or_default();
            require(
                !stack.contains(&EGG) && !stack.contains(&5678),
                (
                    "targuna/actions_tortoise_eggs.lua:81: expected no egg for the second player at",
                    at,
                    "seen",
                    stack,
                ),
            )
        }
        .await;
        let left = full_e2ef4::keep_alive(first, scene.leave(&mut second)).await;
        played?;
        left
    })
    .await
}

/// the_thieves_guild_quest/creaturescripts_nomad_kill.lua:3: the kill counts for the party, and
/// party.lua:134 leaves only the killer where the party does not share its experience.
async fn party_quest(scene: &Scene<'_, '_>, shared: bool) -> TestResult {
    use oteryn_protocol_oteryn::{
        chat::ChatSpeechMode,
        party::{PartyDisposition, PartyIntent},
    };
    const PREFIX: &str = "oteryn:quest-progress/quest/u8_2/the_thieves_guild_quest/";
    const QUEST: &str = "oteryn:quest.the_thieves_guild_quest";
    const NOMAD: &str = "oteryn:creature.nomad";
    // Where the map has nomads of its own.
    let camp = spot((33029, 32765, 0));
    let start = scene::approach(scene.world, camp, false)?;
    for index in [TALL, SECOND] {
        scene
            .reset(index, &progress(QUEST, PREFIX, &[("mission04", 3)]))
            .await?;
    }
    visit(scene, TALL, start, &[], async |hunter| {
        let mut member = join(scene, hunter, start).await?;
        let played: TestResult = async {
            let ok = PartyDisposition::Ok;
            full_row_g15::see_each_other(hunter, &mut member, scene.clients).await?;
            let invited = PartyIntent::Invite(full_row_a07::own_actor(&member)?);
            full_row_a07::party_command(hunter, Some(invited), ok).await?;
            let invitation = full_row_a07::party_command(&mut member, None, ok)
                .await?
                .invitations
                .into_iter()
                .next()
                .ok_or("PREREQUISITE expected an invitation, seen none")?;
            let accepted = PartyIntent::Accept(invitation.handle);
            full_row_a07::party_command(&mut member, Some(accepted), ok).await?;
            if shared {
                hunter
                    .chat(&oteryn_dev_client::ChatIntent::Say {
                        mode: ChatSpeechMode::Say,
                        text: "/sharedxp on".into(),
                    })
                    .await?;
            }
            let party = full_row_a07::party_command(hunter, None, ok).await?;
            require(
                party.members.len() == 2 && party.shared_xp_enabled == shared,
                ("PREREQUISITE party", &party),
            )?;
            let killed = async {
                let nomad = full_row_p05::spawn_beside(hunter, scene.world, NOMAD, ROW).await?;
                full_row_p05::hunt_target(hunter, NOMAD, nomad).await?;
                Ok(())
            };
            full_e2ef4::keep_alive(&mut member, killed).await?;
            await_values(scene, hunter, TALL, PREFIX, &[("mission04", 4)])
                .await
                .map_err(|error| format!("the killer: {error}"))?;
            let other: Values = if shared {
                &[("mission04", 4)]
            } else {
                &[("mission04", 3)]
            };
            await_values(scene, &mut member, SECOND, PREFIX, other)
                .await
                .map_err(|error| format!("the other member: {error}"))?;
            Ok(())
        }
        .await;
        let gone = async {
            let leave = Some(PartyIntent::Leave);
            full_row_a07::party_command(&mut member, leave, PartyDisposition::Ok)
                .await
                .ok();
            scene.leave(&mut member).await
        };
        let left = full_e2ef4::keep_alive(hunter, gone).await;
        played?;
        left
    })
    .await
}

/// Walks over the whole turtle: one of its tiles has to carry the player to another turtle.
async fn turtle(scene: &Scene<'_, '_>, back: Spot) -> TestResult {
    let back = spot(back);
    let start = scene::approach(scene.world, back, false)?;
    scene
        .reset(
            TALL,
            &[Progress {
                quest: "oteryn:quest.the_shattered_isles_quest".into(),
                track:
                    "oteryn:quest-progress/quest/u7_8/the_shattered_isles/access_to_laguna_island"
                        .into(),
                value: 1,
            }],
        )
        .await?;
    visit(scene, TALL, start, &[], async |client| {
        let mut tried = Vec::new();
        for (dy, dx) in (-3_i16..=3).flat_map(|dy| (-2_i16..=2).map(move |dx| (dy, dx))) {
            let (Some(x), Some(y)) = (
                back.x.checked_add_signed(dx),
                back.y.checked_add_signed(dy),
            ) else {
                continue;
            };
            let floor = back.floor;
            let goal = TilePos { x, y, floor };
            let here = tile(client.world_spatial().actor_position)?;
            let Some(path) = route(scene.world, here, |at| at == goal) else {
                continue;
            };
            for direction in path {
                client.step_retrying(direction).await?;
                client.service_liveness(Duration::from_millis(100)).await?;
                let now = tile(client.world_spatial().actor_position)?;
                let carried = TURTLES
                    .iter()
                    .any(|&other| spot(other) != back && near(now, spot(other), 1));
                if carried {
                    return Ok(());
                }
            }
            tried.push((x, y));
        }
        Err(format!(
            "expected a way to another turtle from {back:?} (scripts/movements/teleport/turtles.lua:1-34), walked {tried:?}"
        )
        .into())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_case_has_its_own_name() {
        let names: std::collections::BTreeSet<_> =
            cases().into_iter().map(|case| case.name).collect();
        assert_eq!(names.len(), cases().len());
    }

    #[test]
    fn a_batch_needs_a_start_and_a_length() -> TestResult {
        assert_eq!(batch(None)?, BATCH_DEFAULT);
        assert_eq!(batch(Some("60:5"))?, (60, 5));
        for bad in ["", "4", "4:0", ":3", "a:b"] {
            assert!(batch(Some(bad)).is_err());
        }
        Ok(())
    }
}
