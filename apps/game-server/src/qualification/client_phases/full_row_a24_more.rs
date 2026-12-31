//! OTERYN_E2E_ROW_PART=1. Crystal 201189f8, data-global/scripts unless noted.
//! Batch 0 covers quest tools, 1 movement events, 2 special routes and gates, 3 additional tools, 4 carried items and repairs, 5 skinning and gathering, 6 combination tools and remains.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Target {
    Item(u16),
    Sewer(u16),
    Aid(u16),
    Uid(u16),
    At(TilePos, u16),
}
use Target::*;
#[derive(Clone, Copy, Debug)]
enum Spot {
    Start,
    Trigger,
    Fixed(TilePos),
    Home,
}
use Spot::*;
#[derive(Clone, Copy, Debug)]
enum Check {
    Magic(Spot, u32),
    Advance(&'static str),
    Speech(&'static str),
    Sprite(u16),
}
use Check::*;
type Case = (&'static str, Target, u32, Spot, &'static [Check]);
const fn point(x: u16, y: u16, z: i8) -> Spot {
    Fixed(pos(x, y, z))
}
const fn place(x: u16, y: u16, z: i8, id: u16) -> Target {
    At(pos(x, y, z), id)
}
const PUFF: Check = Magic(Trigger, 3);
const FLASH: Check = Magic(Trigger, 11);
const BACK: Check = Magic(Start, 11);
const TEAR: &[Check] = &[
    Advance("You found a small dragon tear. You pocket it quickly."),
    Magic(Start, 3),
];

// lib/register_actions.lua and actions/other/fishing.lua. No worms, so no catch roll changes the water.
const TOOLS: &[Case] = &[
    ("sea-light", place(33031, 31758, 8, 7806), 3456, Start, &[]),
    (
        "rubble",
        place(32619, 31514, 9, 5709),
        3456,
        Start,
        &[
            Advance("You can't remove this pile since it's currently holding up the tunnel."),
            Sprite(5709),
        ],
    ),
    (
        "dirty",
        Item(12561),
        3483,
        Start,
        &[Magic(Trigger, 2), Sprite(12561)],
    ),
    (
        "spent",
        Item(12560),
        3483,
        Start,
        &[Magic(Trigger, 2), Sprite(12560)],
    ),
    (
        "desert",
        Item(13989),
        3483,
        Start,
        &[Magic(Trigger, 2), Sprite(13989)],
    ),
    (
        "spent-desert",
        Item(13988),
        3483,
        Start,
        &[Magic(Trigger, 2), Sprite(13988)],
    ),
    (
        "nonfishable",
        Item(4609),
        3483,
        Start,
        &[Magic(Trigger, 2), Sprite(4609)],
    ),
    ("sand", Item(231), 3457, Start, &[PUFF]),
    (
        "no-tear",
        place(33064, 32435, 10, 19099),
        3457,
        Start,
        &[Advance("You find nothing of interest.")],
    ),
    (
        "tear-one",
        place(33064, 32435, 10, 19099),
        3457,
        Start,
        TEAR,
    ),
    (
        "tear-two",
        place(33061, 32428, 10, 19099),
        3457,
        Start,
        TEAR,
    ),
    (
        "tear-three",
        place(33065, 32423, 10, 19099),
        3457,
        Start,
        TEAR,
    ),
    (
        "scroll",
        Aid(4654),
        3457,
        Start,
        &[
            Advance("You found a piece of the scroll. You pocket it quickly."),
            Magic(Start, 3),
        ],
    ),
    (
        "torn",
        Aid(4668),
        3457,
        Start,
        &[
            Advance("A torn scroll piece emerges. Probably gnawed off by rats."),
            Magic(Start, 3),
        ],
    ),
    (
        "statue",
        place(33277, 31754, 7, 2071),
        3456,
        Start,
        &[PUFF, Sprite(2066)],
    ),
    ("naginata", Aid(40031), 3456, Start, &[PUFF]),
    (
        "ice-north",
        place(32399, 31051, 7, 7185),
        3456,
        Start,
        &[
            PUFF,
            Sprite(7186),
            Magic(point(32397, 31048, 7), 11),
            Magic(point(32399, 31048, 7), 11),
        ],
    ),
    (
        "ice-west",
        place(32394, 31062, 7, 7185),
        3456,
        Start,
        &[
            PUFF,
            Sprite(7186),
            Magic(point(32388, 31059, 7), 11),
            Magic(point(32390, 31062, 7), 11),
            Magic(point(32389, 31062, 7), 11),
            Magic(point(32387, 31064, 7), 11),
        ],
    ),
    (
        "ice-south",
        place(32393, 31072, 7, 7185),
        3456,
        Start,
        &[
            PUFF,
            Sprite(7186),
            Magic(point(32391, 31071, 7), 11),
            Magic(point(32390, 31069, 7), 11),
            Magic(point(32389, 31069, 7), 11),
            Magic(point(32388, 31074, 7), 11),
            Magic(point(32386, 31073, 7), 11),
            Magic(point(32387, 31072, 7), 11),
        ],
    ),
    (
        "library-denied",
        place(32177, 31925, 7, 2028),
        3453,
        Start,
        &[PUFF],
    ),
    (
        "library",
        place(32177, 31925, 7, 2028),
        3453,
        point(32515, 32535, 12),
        &[Magic(point(32515, 32535, 12), 11)],
    ),
    (
        "wood",
        Item(11340),
        3456,
        Start,
        &[Speech(
            "The cracked part of the table lets you cut out a large chunk of wood with your pick.",
        )],
    ),
];

// movements/teleport, movements/rookgaard and world_changes. Distinguish the
// previous square (fromPosition) from the trigger on which the player stands.
const EVENTS: &[Case] = &[
    (
        "mechanical-dirty",
        Item(12561),
        9306,
        Start,
        &[Magic(Trigger, 2), Sprite(12561)],
    ),
    (
        "mechanical-spent",
        Item(12560),
        9306,
        Start,
        &[Magic(Trigger, 2), Sprite(12560)],
    ),
    (
        "mechanical-desert",
        Item(13989),
        9306,
        Start,
        &[Magic(Trigger, 2), Sprite(13989)],
    ),
    (
        "mechanical-desert-spent",
        Item(13988),
        9306,
        Start,
        &[Magic(Trigger, 2), Sprite(13988)],
    ),
    (
        "mechanical-nonfishable",
        Item(4609),
        9306,
        Start,
        &[Magic(Trigger, 2), Sprite(4609)],
    ),
    (
        "mechanical-ordinary",
        Item(4597),
        9306,
        Start,
        &[Magic(Trigger, 2), Sprite(4597)],
    ),
    (
        "bridge",
        Aid(50998),
        0,
        point(32092, 32177, 6),
        &[
            Magic(point(32092, 32177, 6), 13),
            Advance("You need to be at least Level 2 in order to pass."),
        ],
    ),
    (
        "shrine-low",
        place(32356, 31780, 9, 0),
        0,
        Start,
        &[
            BACK,
            Speech("Only players of level 30 or higher may enter this portal."),
        ],
    ),
    (
        "shrine-home",
        place(32191, 31419, 2, 0),
        0,
        Home,
        &[Magic(Home, 11)],
    ),
    ("guild-home", Aid(4253), 0, Home, &[FLASH, Magic(Home, 11)]),
    (
        "roof-low",
        Aid(30032),
        0,
        point(32210, 31134, 7),
        &[
            Speech(
                "You have to be a honorary barbarian to access the roof. Talk to the Jarl about it.",
            ),
            Magic(point(32210, 31134, 7), 11),
        ],
    ),
    (
        "roof",
        Aid(30032),
        0,
        point(32212, 31131, 5),
        &[Magic(point(32212, 31131, 5), 11)],
    ),
    ("cathedral-return", Uid(35021), 0, Start, &[FLASH]),
    (
        "cathedral-exit",
        Uid(35022),
        0,
        point(32615, 32482, 9),
        &[FLASH],
    ),
    (
        "nightmare",
        Uid(64001),
        0,
        point(33497, 32616, 8),
        &[FLASH, Magic(point(33497, 32616, 8), 11)],
    ),
    (
        "nightmare-ladder",
        Aid(64103),
        0,
        point(33475, 32641, 10),
        &[FLASH, Magic(point(33475, 32641, 10), 11)],
    ),
    (
        "fury-denied",
        Aid(9710),
        0,
        Start,
        &[
            BACK,
            Speech(
                "Only Premium promoted players of level 60 or higher are able to enter this portal.",
            ),
        ],
    ),
    (
        "gnomprona",
        place(33660, 32895, 14, 0),
        0,
        point(33669, 32933, 15),
        &[FLASH, Magic(point(33669, 32933, 15), 11)],
    ),
    (
        "magma-denied",
        place(33714, 32797, 14, 0),
        0,
        Start,
        &[PUFF, Advance("You don't have access to this teleport yet.")],
    ),
    (
        "lever-one",
        place(32645, 32465, 9, 2772),
        0,
        Start,
        &[Sprite(2773)],
    ),
    (
        "lever-stuck",
        place(32645, 32465, 9, 2772),
        0,
        Start,
        &[Speech("It doesn't move."), Sprite(2773)],
    ),
    (
        "lever-two",
        place(32647, 32483, 9, 2772),
        0,
        Start,
        &[Sprite(2773)],
    ),
    (
        "lever-three",
        place(32619, 32523, 9, 2772),
        0,
        Start,
        &[Sprite(2773)],
    ),
    (
        "lever-four",
        place(32610, 32523, 9, 2772),
        0,
        Start,
        &[Sprite(2773)],
    ),
    (
        "lever-five",
        place(32583, 32482, 9, 2772),
        0,
        Start,
        &[Sprite(2773)],
    ),
    (
        "lever-six",
        place(32584, 32465, 9, 2772),
        0,
        Start,
        &[Sprite(2773)],
    ),
    (
        "cathedral-enter",
        Uid(35021),
        0,
        point(32615, 32485, 10),
        &[FLASH],
    ),
    ("banuta-denied", Aid(50084), 0, Start, &[BACK]),
    (
        "shrine-enter",
        place(32356, 31780, 9, 0),
        0,
        point(32192, 31419, 2),
        &[],
    ),
    (
        "shrine-return",
        place(32191, 31419, 2, 0),
        0,
        point(32360, 31781, 9),
        &[Magic(point(32360, 31781, 9), 11)],
    ),
];
const ORAMOND: &[Check] = &[
    Magic(Trigger, 9),
    Speech("Slrrp!"),
    Magic(point(33668, 31887, 5), 11),
];
const ROUTES: &[Case] = &[
    (
        "magic-door",
        Item(17318),
        0,
        point(32292, 32293, 7),
        &[BACK, Magic(point(32292, 32293, 7), 11)],
    ),
    (
        "vocation-denied",
        Uid(22001),
        0,
        Start,
        &[Advance(
            "The door seems to be sealed against unwanted intruders.",
        )],
    ),
    ("lock-pick", place(32337, 31812, 6, 7892), 7889, Start, &[]),
    (
        "follow-quest",
        Aid(10137),
        0,
        Start,
        &[Advance(
            "The door seems to be sealed against unwanted intruders.",
        )],
    ),
    (
        "follow-level",
        Item(1646),
        0,
        Start,
        &[Advance("Only the worthy may pass.")],
    ),
    (
        "oramond-50511",
        Uid(50511),
        0,
        point(33668, 31887, 5),
        ORAMOND,
    ),
    (
        "oramond-50514",
        Uid(50514),
        0,
        point(33668, 31887, 5),
        ORAMOND,
    ),
    (
        "oramond-50515",
        Uid(50515),
        0,
        point(33668, 31887, 5),
        ORAMOND,
    ),
    (
        "glooth",
        Aid(36489),
        0,
        point(33559, 31970, 12),
        &[
            Magic(Start, 9),
            Magic(point(33559, 31970, 12), 9),
            Speech("Slrrp!"),
        ],
    ),
    (
        "dragolisk-out",
        place(33216, 31126, 14, 0),
        0,
        point(33186, 31190, 7),
        &[Magic(point(33186, 31190, 7), 11)],
    ),
    (
        "dragolisk-in",
        place(33187, 31190, 7, 0),
        0,
        point(33217, 31123, 14),
        &[Magic(point(33217, 31123, 14), 11)],
    ),
    (
        "vengoth",
        Aid(50220),
        0,
        point(32943, 31553, 1),
        &[Magic(point(32943, 31553, 1), 48)],
    ),
    (
        "ab-dendriel",
        Aid(9700),
        0,
        point(32667, 31681, 6),
        &[Magic(point(32667, 31681, 6), 3)],
    ),
    (
        "thais-guild",
        Aid(5555),
        0,
        point(32308, 32267, 7),
        &[Magic(point(32308, 32267, 7), 13)],
    ),
    (
        "bulltaur-in",
        Aid(10536),
        0,
        point(32872, 32374, 8),
        &[BACK, Magic(point(32872, 32374, 8), 11)],
    ),
    (
        "bulltaur-out",
        Aid(10537),
        0,
        point(32800, 32367, 8),
        &[BACK, Magic(point(32800, 32367, 8), 11)],
    ),
    (
        "fibula-in",
        Aid(50390),
        0,
        point(33651, 31942, 7),
        &[
            Magic(Start, 9),
            Magic(point(33651, 31942, 7), 9),
            Speech("Slrrp!"),
        ],
    ),
    (
        "fibula-out",
        Aid(50391),
        0,
        point(32172, 32439, 8),
        &[
            Magic(Start, 45),
            Magic(point(32172, 32439, 8), 45),
            Speech("Slrrp!"),
        ],
    ),
    (
        "island-low",
        Aid(15998),
        0,
        Start,
        &[BACK, Advance("You need level 999 to enter here.")],
    ),
    (
        "island",
        Aid(15998),
        0,
        point(32832, 32435, 7),
        &[
            BACK,
            Magic(point(32832, 32435, 7), 11),
            Advance("Congratulations!"),
        ],
    ),
    (
        "island-exit",
        Aid(15999),
        0,
        point(32883, 32527, 11),
        &[BACK, Magic(point(32883, 32527, 11), 11)],
    ),
];

const EXTRA: &[Case] = &[
    ("sewer-energy", Uid(3071), 3304, Start, &[Magic(Start, 12)]),
    (
        "voting",
        place(33701, 31948, 5, 0),
        0,
        Start,
        &[BACK, Speech("Slrrp!")],
    ),
    (
        "sewer-grate",
        Uid(3073),
        3304,
        Start,
        &[Speech("You have used the crowbar on a grate.")],
    ),
    (
        "sewer-knot",
        Uid(3074),
        3304,
        Start,
        &[Speech("You have used the crowbar on a knot.")],
    ),
    (
        "postman",
        place(32013, 31562, 4, 3501),
        3304,
        Start,
        &[Magic(Trigger, 13)],
    ),
    (
        "ape-cask",
        Aid(40041),
        3304,
        Start,
        &[Magic(Trigger, 5), Sprite(3134)],
    ),
    (
        "spores",
        Item(3920),
        3468,
        Start,
        &[
            Magic(Trigger, 14),
            Speech("You retrieve spores from a mushroom."),
        ],
    ),
    ("fool-sulphur", Item(390), 3468, Start, &[Magic(Trigger, 8)]),
    (
        "fine-sulphur",
        Item(390),
        3468,
        Start,
        &[
            Magic(Trigger, 14),
            Speech("You retrieve a fine sulphur from a lava hole."),
        ],
    ),
    (
        "frostbite",
        Item(7261),
        3469,
        Start,
        &[
            Magic(Trigger, 13),
            Speech("You cut a leaf from a frostbite herb."),
        ],
    ),
    (
        "cactus",
        Item(3647),
        3469,
        Start,
        &[
            Magic(Trigger, 15),
            Sprite(3646),
            Speech("You cut a flower from a cactus."),
        ],
    ),
    (
        "bush",
        Item(3753),
        3469,
        Start,
        &[
            Magic(Trigger, 15),
            Sprite(3750),
            Speech("You cut a flower from a bush."),
        ],
    ),
    (
        "shave",
        place(32659, 31852, 13, 114),
        3469,
        Start,
        &[Speech(
            "This is probably the most foolish thing you've ever done!",
        )],
    ),
    (
        "shaved",
        place(32659, 31852, 13, 114),
        3469,
        Start,
        &[Speech("God shave the emperor. Some fool already did it.")],
    ),
    (
        "flower",
        Aid(4200),
        3469,
        Start,
        &[Speech(
            "The stubborn flower has ruined your knife but at least you got it.",
        )],
    ),
    (
        "oramond-route",
        Aid(13400),
        0,
        point(33634, 31891, 6),
        &[BACK, Speech("Slrrp!")],
    ),
    (
        "sewer-spent",
        Sewer(4609),
        9306,
        Start,
        &[Magic(Trigger, 2), Sprite(4609)],
    ),
    ("sewer-cast", Sewer(4597), 9306, Start, &[Magic(Trigger, 2)]),
];

const COMBINATION: &[Case] = &[
    ("driller", Item(3696), 9598, Start, &[Sprite(3695)]),
    ("stabber", Item(3702), 9594, Start, &[Sprite(3701)]),
    ("gear", Item(17153), 9596, Start, &[Sprite(17151)]),
];
const GATHER: &[Case] = &[
    (
        "rake-ring",
        Item(6094),
        3452,
        Start,
        &[PUFF, Speech("You have found a ring.")],
    ),
    (
        "rake-stone",
        place(32617, 31863, 7, 0),
        3452,
        Start,
        &[Speech("*scratch* *scratch*")],
    ),
    (
        "cold-plant",
        Item(10735),
        5908,
        Start,
        &[Speech(
            "The plant feels cold but dry and very soft. You streak the plant gently with your knife and put a fragment in the almanach.",
        )],
    ),
    (
        "sweet-plant",
        Item(10697),
        5908,
        Start,
        &[Speech(
            "You cut a leaf from a branch and put it in the almanach. It smells strangely sweet and awfully bitter at the same time.",
        )],
    ),
];
const REPAIRS: &[Case] = &[
    (
        "hammer-wall",
        Aid(42502),
        3460,
        Start,
        &[Advance("You fixed this broken wall.")],
    ),
    (
        "rail-wood",
        Aid(40021),
        3460,
        Start,
        &[Speech("KLING KLONG!")],
    ),
    (
        "rail-track",
        Aid(40021),
        3460,
        Start,
        &[Speech("KLING KLONG!")],
    ),
    (
        "bucket-fill",
        Item(12721),
        12819,
        Start,
        &[Advance(
            "You fill the magical bog water into the prepared bucket. You fill the magical bog water into the prepared bucket. The bucket seems to hold the water but for how long?",
        )],
    ),
    (
        "bucket-pour",
        Item(232),
        12722,
        Start,
        &[Magic(Trigger, 68)],
    ),
    (
        "grinder",
        Item(21573),
        16122,
        Start,
        &[
            Magic(Trigger, 169),
            Advance("You grind a green crystal splinter into fine, pinch of crystal dust."),
        ],
    ),
];
fn locate(world: &BundleWorld, bytes: &[u8], cases: &[Case]) -> TestResult<Vec<Option<Site>>> {
    let mut wanted = BTreeMap::<Target, Vec<usize>>::new();
    for (i, case) in cases.iter().enumerate() {
        wanted.entry(case.1).or_default().push(i);
    }
    let mut found = vec![None; cases.len()];
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        for cell in sector.tiles {
            let at = TilePos {
                x: cell.x,
                y: cell.y,
                floor: sector.floor,
            };
            for (n, item) in cell.items.iter().filter(|i| i.depth == 0).enumerate() {
                let Ok(ordinal) = u8::try_from(n) else {
                    continue;
                };
                let appearance =
                    crate::map::palette_appearance(&manifest.palette[item.palette as usize].key)
                        .unwrap_or_default();
                let action = item.attrs.action.unwrap_or_default();
                for selector in [
                    At(at, 0),
                    At(at, appearance),
                    Item(appearance),
                    Sewer(appearance),
                    Aid(action),
                    Uid(item.attrs.unique.unwrap_or_default()),
                ] {
                    if !wanted.contains_key(&selector)
                        || matches!(selector, Sewer(_))
                            && !(at.floor == -8
                                && (32736..=32854).contains(&at.x)
                                && (31142..=31260).contains(&at.y))
                        || selector == Aid(4200) && at != pos(32349, 32361, 7)
                        || selector == Aid(40041) && appearance != 4848
                        || selector == Item(1646) && !(1050..=1100).contains(&action)
                        || selector == Aid(10137)
                            && !QUEST_DOORS.iter().any(|pair| pair.0 == appearance)
                        || world.facts().house_id(at).is_some()
                    {
                        continue;
                    }
                    let object = Object {
                        at,
                        ordinal,
                        appearance,
                    };
                    if let Some((_, stand)) = client_row_m05::nearest_public_door(
                        world,
                        TOWN,
                        std::iter::once(object),
                        |o| o.at,
                    ) && let Some(indices) = wanted.remove(&selector)
                    {
                        for i in indices {
                            found[i] = Some(Site {
                                object,
                                stand,
                                action,
                            });
                        }
                    }
                }
            }
        }
        Ok(())
    })?;
    Ok(found)
}

async fn prepare(clients: &SeamClients<'_>, name: &str) -> TestResult {
    let (quest, tracks): (&str, &[(&str, i64)]) = match name {
        "tear-one" | "tear-two" | "tear-three" => (
            "the_gravedigger_of_drefia_quest",
            &[("u10_10/the_gravedigger_of_drefia/mission14", 1)],
        ),
        "scroll" => (
            "the_gravedigger_of_drefia_quest",
            &[("u10_10/the_gravedigger_of_drefia/mission49", 1)],
        ),
        "torn" => (
            "the_gravedigger_of_drefia_quest",
            &[("u10_10/the_gravedigger_of_drefia/mission71", 1)],
        ),
        "statue" => (
            "tibia_tales",
            &[
                ("u8_7/jack_future_quest/quest_line", 7),
                ("u8_7/jack_future_quest/statue", 1),
            ],
        ),
        "ice-north" | "ice-west" | "ice-south" => (
            "the_ice_islands_quest",
            &[
                ("u8_0/the_ice_islands/questline", 3),
                ("u8_0/the_ice_islands/mission02", 1),
            ],
        ),
        "rake-ring" => (
            "the_shattered_isles_quest",
            &[("u7_8/the_shattered_isles/the_governor_daughter", 1)],
        ),
        "rake-stone" => (
            "threatened_dreams_quest",
            &[("u11_40/threatened_dreams/mission04/grumpy_stone", 1)],
        ),
        "cold-plant" | "sweet-plant" => {
            return character_prep::seed_quest_track(
                clients,
                1,
                "oteryn:quest.an_interest_in_botany_quest",
                "oteryn:quest-progress/an-interest-in-botany/stage",
                if name == "cold-plant" { 1 } else { 2 },
            )
            .await;
        }
        "sea-light" => ("sea_of_light_quest", &[("u8_54/sea_of_light/questline", 4)]),
        "rubble" => (
            "the_hidden_city_of_beregar_quest",
            &[("u8_4/the_hidden_city_of_beregar/ore_wagon", 1)],
        ),
        "postman" => (
            "the_postman_missions_quest",
            &[("u7_24/the_postman_missions/mission02", 1)],
        ),
        "fine-sulphur" | "frostbite" | "cactus" | "bush" => (
            "the_ice_islands_quest",
            &[("u8_0/the_ice_islands/questline", 21)],
        ),
        "fool-sulphur" => (
            "what_a_foolish_quest",
            &[("u8_1/what_afoolish_quest/questline", 21)],
        ),
        "shave" => (
            "what_a_foolish_quest",
            &[
                ("u8_1/what_afoolish_quest/questline", 11),
                ("u8_1/what_afoolish_quest/shave_emperor", 0),
            ],
        ),
        "shaved" => (
            "what_a_foolish_quest",
            &[
                ("u8_1/what_afoolish_quest/questline", 11),
                ("u8_1/what_afoolish_quest/shave_emperor", 1),
            ],
        ),
        "lock-pick" => (
            "the_thieves_guild_quest",
            &[("u8_2/the_thieves_guild_quest/mission02", 1)],
        ),
        "library" => (
            "the_secret_library_quest",
            &[("u11_80/the_secret_library/library_permission", 7)],
        ),
        "roof" => (
            "the_ice_islands_quest",
            &[("u8_0/barbarian_test/questline", 8)],
        ),
        "island" | "island-exit" => {
            return character_prep::prepare_build(clients, 1, 999, "knight").await;
        }
        "shrine-enter" => return character_prep::prepare_build(clients, 1, 30, "knight").await,
        _ => return Ok(()),
    };
    for &(track, value) in tracks {
        character_prep::seed_quest_track(
            clients,
            1,
            &format!("oteryn:quest.{quest}"),
            &format!("oteryn:quest-progress/quest/{track}"),
            value,
        )
        .await?;
    }
    Ok(())
}

fn direction(stand: TilePos, at: TilePos) -> StepDirection {
    if stand.x < at.x {
        StepDirection::East
    } else if stand.x > at.x {
        StepDirection::West
    } else if stand.y < at.y {
        StepDirection::South
    } else {
        StepDirection::North
    }
}

async fn play(
    client: &mut DevClientSession,
    world: &BundleWorld,
    site: Site,
    case: Case,
    home: Option<TilePos>,
) -> TestResult {
    let (name, _, tool, end, checks) = case;
    let at = site.object.at;
    let stand = site.stand;
    let basis = spatial_basis::current(client)?;
    let position = |spot| -> TestResult<TilePos> {
        match spot {
            Start => Ok(stand),
            Trigger => Ok(at),
            Fixed(p) => Ok(p),
            Home => home.ok_or_else(|| "expected home temple, absent".into()),
        }
    };
    // voting_oramond.lua indexes the server calendar. Assume UTC for the qualification node.
    let expected = if name == "voting" {
        let days = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs()
            / 86400;
        match (days + 4) % 7 {
            1 | 6 => pos(31254, 32604, 9),
            3 => pos(31061, 32605, 9),
            _ => pos(33459, 31715, 9),
        }
    } else {
        position(end)?
    };
    let mut cues = Vec::new();
    let mut sprite = None;
    for &check in checks {
        match check {
            Magic(spot, id) => cues.push(Cue::EffectAt(basis.position(position(spot)?), id)),
            Advance(s) => cues.push(Cue::TextAs("advance".into(), s.into())),
            Speech(s) => cues.push(Cue::TextAs("local:MonsterSay".into(), s.into())),
            Sprite(id) => sprite = Some(id),
        }
    }
    if name == "sewer-energy" {
        // register_actions.lua accumulates each offset on the previous position.
        let mut square = stand;
        for dx in -1..=1 {
            for dy in -1..=1 {
                square.x = square.x.checked_add_signed(dx).ok_or("invalid sewer x")?;
                square.y = square.y.checked_add_signed(dy).ok_or("invalid sewer y")?;
                cues.push(Cue::EffectAt(basis.position(square), 49));
            }
        }
    }
    if name == "rubble" {
        let map = client
            .session_mut()
            .world_map_snapshot()
            .ok_or("expected visible tunnel, absent")?;
        let support = |p, id| -> TestResult<bool> {
            let cell = map
                .tiles
                .iter()
                .find(|cell| tile(cell.position).ok() == Some(p))
                .ok_or_else(|| format!("expected visible tunnel support at {p:?}, absent"))?;
            Ok(cell.items.iter().any(|i| i.appearance_id == id))
        };
        if support(pos(32617, 31513, 9), 1272)? && support(pos(32617, 31514, 9), 1624)? {
            return Err("expected unsupported tunnel, both supports present".into());
        }
    }
    let start = tile(client.world_spatial().actor_position)?;
    full_row_a17::require(
        start == stand,
        (name, "expected start", stand, "seen", start),
    )?;
    client.service_liveness(Duration::from_millis(200)).await?;
    let mut seen = Seen::start(client);
    let nail = if name == "sewer-cast" {
        Some((
            full_row_w19b::handle(client, 953)?,
            client
                .actor_vitals()
                .ok_or("expected pre-cast health, absent")?
                .health,
        ))
    } else {
        None
    };
    let pick = if name == "lock-pick" {
        Some(full_row_w19b::handle(client, 7889)?)
    } else {
        None
    };
    let answer = if tool == 0
        && !name.starts_with("lever-")
        && !matches!(name, "magic-door" | "vocation-denied")
    {
        format!("{:?}", client.step(direction(stand, at)).await?)
    } else {
        use_once(client, world, site.object, tool, &mut seen).await?
    };
    seen.watch(client, Duration::from_millis(600)).await?;
    if name == "sea-light" {
        match counts(client)?.get(&9697).copied().unwrap_or_default() {
            0 => cues.push(Cue::EffectAt(basis.position(stand), 3)),
            1 => cues.push(Cue::TextAs("local:MonsterSay".into(), "*crush*".into())),
            n => return Err(format!("sea-light expected zero or one stone, saw {n}").into()),
        }
    }
    if matches!(tool, 9594 | 9596 | 9598) {
        let items = counts(client)?;
        let ready = items
            .get(&u16::try_from(tool)?)
            .copied()
            .unwrap_or_default();
        let jammed = items
            .get(&u16::try_from(tool + 1)?)
            .copied()
            .unwrap_or_default();
        full_row_a17::require(
            ready + jammed == 1,
            (name, "expected one ready or jammed tool, saw", items),
        )?;
        if jammed == 1 {
            sprite = Some(site.object.appearance);
            cues.push(Cue::TextAs(
                "local:MonsterSay".into(),
                "Oh no! Your tool is jammed and can't be used for a minute.".into(),
            ));
        }
    }
    if let Some((nail, health)) = nail {
        let now = client
            .actor_vitals()
            .ok_or("expected post-cast health, absent")?
            .health;
        let retained = client
            .inventory()
            .ok_or("expected nail inventory, absent")?
            .entries
            .iter()
            .any(|i| i.handle == nail);
        let fish = provisioning::item_reference(&provisioning::item_index()?, 9307)?;
        let received = full_row_w03::inventory_quantities(client)?
            .get(&fish.get())
            .copied()
            .unwrap_or_default();
        full_row_a17::require(
            received == u64::from(!retained),
            (
                "expected mechanical fish count",
                u64::from(!retained),
                "saw",
                received,
                &seen,
            ),
        )?;
        if now != health {
            full_row_a17::require(
                retained && health.checked_sub(35) == Some(now),
                (
                    "sewer shock expected retained nail and 35 damage",
                    health,
                    "seen",
                    now,
                    retained,
                    &seen,
                ),
            )?;
            cues.push(Cue::EffectAt(basis.position(at), 12));
            cues.push(Cue::TextAs(
                "local:MonsterSay".into(),
                "Yikes! That DID hurt!".into(),
            ));
        }
        if retained {
            sprite = Some(4597);
        } else {
            sprite = Some(4609);
            cues.push(Cue::TextAs(
                "local:MonsterSay".into(),
                "You have caught one of the elusive mechanical fishes!".into(),
            ));
        }
    }
    if let Some(pick) = pick {
        let intact = client
            .inventory()
            .ok_or("expected lock pick inventory, absent")?
            .entries
            .iter()
            .any(|i| i.handle == pick);
        let index = provisioning::item_index()?;
        let reward = provisioning::item_reference(&index, 227)?;
        let received = full_row_w03::inventory_quantities(client)?
            .get(&reward.get())
            .copied()
            .unwrap_or_default();
        full_row_a17::require(
            received == u64::from(intact),
            (
                "lock pick expected reward count",
                u64::from(intact),
                "seen",
                received,
                &seen,
            ),
        )?;
        let words = if intact {
            "Your lock pick open this chest!"
        } else {
            "Your lock pick broke."
        };
        cues.push(Cue::TextAs("advance".into(), words.into()));
    }
    let result = seen.require(client, Duration::from_secs(2), &cues).await;
    let landed = tile(client.world_spatial().actor_position)?;
    let shown = pose(client, site.object).map(|p| p.1);
    let east = name.starts_with("roof");
    let facing = client.world_entities().and_then(|entities| {
        entities
            .iter()
            .find(|e| &e.entity.identity == entities.own_identity())
            .and_then(|e| {
                use oteryn_dev_client::EntityDetail;
                match e.detail {
                    EntityDetail::Actor { direction, .. }
                    | EntityDetail::ActorWithIcons { direction, .. } => Some(direction),
                    _ => None,
                }
            })
    });
    if result.is_err()
        || landed != expected
        || sprite.is_some() && shown != sprite
        || east && facing != Some(StepDirection::East)
    {
        return Err(format!("{name} at {at:?} expected {expected:?} cues={cues:?} sprite={sprite:?} east={east}, saw {landed:?} sprite={shown:?} facing={facing:?} {answer} {seen:?} {result:?}").into());
    }
    Ok(())
}

async fn boost(clients: &SeamClients<'_>, boss: bool) -> TestResult {
    let mut client = connect_world(clients, 0xa4).await?;
    let result = read_boost(&mut client, boss).await;
    harness_support::seed_logout(&mut client).await?;
    result
}
async fn read_boost(client: &mut DevClientSession, boss: bool) -> TestResult {
    // Preserve admission events before issuing the independent daily selection query.
    let mut seen = Seen::default();
    seen.watch(client, Duration::from_secs(2)).await?;
    let selection = client_daily_boost::reward_selection(client).await?;
    let words = if boss {
        let name = creature_sweep::display_name(&selection.boss_key)?;
        format!(
            "Today's boosted boss: {name}.\nBoosted bosses contain more loot and count more kills for your Bosstiary."
        )
    } else {
        let name = creature_sweep::display_name(&selection.creature_key)?;
        format!(
            "Today's boosted creature: {name}.\nBoosted creatures yield more experience points, carry more loot than usual, and respawn at a faster rate."
        )
    };
    seen.require(client, Duration::ZERO, &[Cue::Text(words)])
        .await
}

async fn reward(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult {
    let mut fixture = character_prep::PositionFixture::new(ROW, 1);
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;
    let mut seed = client_row_w10::provision_boss_knight(clients, 1).await?;
    full_e2ef5::unequip(
        &mut seed,
        &[EquipmentSlot::RightHand, EquipmentSlot::LeftHand],
    )
    .await?;
    full_row_w02::grant_armour(&seed, &full_row_w02::ARMOUR).await?;
    harness_support::seed_logout(&mut seed).await?;
    drop(seed);
    let mut seed = connect_world(clients, 0xa4).await?;
    full_row_w02::wear_armour(&mut seed, &full_row_w02::ARMOUR).await?;
    harness_support::seed_logout(&mut seed).await?;
    drop(seed);
    // Each admission grants at most one stack.
    for id in [237, 239, 7643, 23375] {
        let mut seed = connect_world(clients, 0xa4).await?;
        character_prep::grant_item(&seed, id, 100).await?;
        harness_support::seed_logout(&mut seed).await?;
    }
    let mut client = connect_world(clients, 0xa4).await?;
    let prior = full_row_w03::open(&mut client).await?;
    full_row_w02::defeat_faceless_bane(clients, &mut fixture, &mut client, world).await?;
    let opened = full_row_w03::open(&mut client).await?;
    let earned = full_row_w03::earned_group(&prior, &opened).is_some();
    full_row_w03::approach_chest(clients, &mut fixture, &mut client, world).await?;
    harness_support::seed_logout(&mut client).await?;
    drop(client);
    full_row_a17::require(
        earned,
        ("expected new boss reward, saw groups", opened.entries.len()),
    )?;
    let count = opened.entries.len();
    let suffix = if count > 1 { "s" } else { "" };
    let mut client = connect_world(clients, 0xa4).await?;
    let result = Seen::default()
        .require(
            &mut client,
            Duration::from_secs(3),
            &[Cue::Text(format!(
                "You have {count} reward{suffix} in your reward chest."
            ))],
        )
        .await;
    harness_support::seed_logout(&mut client).await?;
    result
}

// captain_bluebear.lua, StdModule.travel: the visual is at the departure square.
async fn sail(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult {
    let captain = npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.captain_bluebear")
        .ok_or("expected Captain Bluebear, absent")?;
    let start =
        character_prep::npc_fixture_tile(world, captain).ok_or("expected public dock, absent")?;
    character_prep::place_released_character(clients, 1, ROW, start, "Bluebear fare").await?;
    let mut client = connect_world(clients, 0xa4).await?;
    let result = passage(&mut client, world, captain).await;
    harness_support::seed_logout(&mut client).await?;
    result
}
async fn passage(
    client: &mut DevClientSession,
    world: &BundleWorld,
    captain: &oteryn_world_bundle::npc::Npc,
) -> TestResult {
    use oteryn_protocol_oteryn::npc_service as wire;

    let actor = npc_lookup::live_npc(client, world, captain).await?;
    let entities = client
        .world_entities()
        .ok_or("expected passenger, absent")?;
    let passenger = entities
        .iter()
        .find(|e| &e.entity.identity == entities.own_identity())
        .and_then(|e| e.display_name)
        .ok_or("expected passenger name, absent")?;
    let name = passenger
        .as_str()
        .map_err(|e| format!("passenger name: {e:?}"))?;
    let start = client.world_spatial().actor_position;
    let mut errors = Vec::new();
    for (words, line) in [
        (
            "hi",
            format!("Welcome on board, {name}. Where can I {{sail}} you today?"),
        ),
        (
            "port hope",
            "Do you seek a passage to Port Hope for 160 gold?".into(),
        ),
        ("yes", "Set the sails!".into()),
    ] {
        let payload = wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
            npc_actor: actor,
            text: words.into(),
        })
        .map_err(|e| format!("Bluebear {words}: {e:?}"))?;
        let mut seen = Seen::start(client);
        let reply = character_prep::command_unless_busy(
            client,
            wire::CAPABILITY_NPC_SERVICE_V1,
            wire::COMMAND_TYPE_NPC_TALK_INTENT,
            &payload,
        )
        .await?;
        let mut cues = vec![Cue::Text(line)];
        let expected = if words == "yes" {
            cues.push(Cue::EffectAt(start, 11));
            pos(32527, 32784, 6)
        } else {
            tile(start)?
        };
        seen.watch(client, Duration::from_millis(500)).await?;
        let result = seen.require(client, Duration::from_secs(2), &cues).await;
        let landed = tile(client.world_spatial().actor_position)?;
        if result.is_err() || landed != expected || reply.status != CommandStatus::Accepted {
            errors.push(format!("Bluebear {words} expected {cues:?} at {expected:?}, saw {:?} {seen:?} at {landed:?}",reply.status));
        }
    }
    full_row_a17::require(errors.is_empty(), errors)
}

pub(super) async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some(cases) = steps
        .check("batch", 1, async {
            match std::env::var("OTERYN_A24_BATCH").as_deref() {
                Ok("0") | Err(std::env::VarError::NotPresent) => Ok(TOOLS),
                Ok("1") => Ok(EVENTS),
                Ok("2") => Ok(ROUTES),
                Ok("3") => Ok(EXTRA),
                Ok("4") => Ok(REPAIRS),
                Ok("5") => Ok(GATHER),
                Ok("6") => Ok(COMBINATION),
                other => Err(format!("A24 expected batch 0/1/2/3/4/5/6, saw {other:?}").into()),
            }
        })
        .await
    else {
        return;
    };
    let Some((accounts, characters)) = steps
        .check(
            "player",
            30,
            character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_P02_ACCOUNT")]),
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
        ROW,
        "tools, stones, two platinum coins, quest tracks, knight levels, door partner and adjacent starts",
        "reach independent tool, gate, login and paid travel conditions",
    );
    if cases.iter().any(|case| case.0 == "rake-ring") {
        Box::pin(skinning(steps, clients)).await;
        steps
            .check("gather-kit", 35, async {
                let mut seed = connect_world(clients, 0xa4).await?;
                let result = character_prep::grant_items(
                    &seed,
                    &[(2445, 1), (3452, 1), (5908, 1), (9392, 1), (11699, 1)],
                )
                .await;
                harness_support::seed_logout(&mut seed).await?;
                result
            })
            .await;
    }
    if cases.iter().any(|case| case.0 == "rake-ring") {
        for (name, claw) in [("watch", false), ("claw", true)] {
            steps
                .check(name, 30, async {
                    let mut client = connect_world(clients, 0xa4).await?;
                    let result = personal(&mut client, claw).await;
                    let logout = harness_support::seed_logout(&mut client).await;
                    result?;
                    logout
                })
                .await;
        }
    }
    if cases.iter().any(|case| case.0 == "hammer-wall") {
        Box::pin(carried(steps, clients)).await;
        steps
            .check("repair-supplies", 40, async {
                let mut seed = connect_world(clients, 0xa4).await?;
                let result = character_prep::grant_items(
                    &seed,
                    &[
                        (953, 6),
                        (3460, 1),
                        (5901, 3),
                        (9114, 1),
                        (9115, 2),
                        (12722, 1),
                        (12819, 1),
                        (16122, 1),
                    ],
                )
                .await;
                harness_support::seed_logout(&mut seed).await?;
                result
            })
            .await;
    }
    steps
        .check("supplies", 40, async {
            let mut client = connect_world(clients, 0xa4).await?;
            let result = character_prep::grant_items(
                &client,
                &[
                    (3035, 2),
                    (3453, 1),
                    (3456, 1),
                    (3457, 1),
                    (3483, 1),
                    (9306, 1),
                    (10310, 1),
                    (16277, 1),
                ],
            )
            .await;
            harness_support::seed_logout(&mut client).await?;
            result
        })
        .await;
    steps
        .check("login-creature", 25, boost(clients, false))
        .await;
    steps.check("login-boss", 25, boost(clients, true)).await;
    if cases.iter().any(|c| c.0 == "sewer-cast") {
        steps
            .check("extra-tools", 35, async {
                let mut client = connect_world(clients, 0xa4).await?;
                let result = character_prep::grant_items(
                    &client,
                    &[(953, 1), (3304, 1), (3468, 1), (3469, 1)],
                )
                .await;
                harness_support::seed_logout(&mut client).await?;
                result
            })
            .await;
    }
    if cases.iter().any(|case| case.0 == "driller") {
        steps
            .check("combination-tools", 35, async {
                let mut seed = connect_world(clients, 0xa4).await?;
                let result = character_prep::grant_items(
                    &seed,
                    &[
                        (5908, 1),
                        (7441, 1),
                        (9582, 1),
                        (9594, 1),
                        (9596, 1),
                        (9598, 1),
                    ],
                )
                .await;
                harness_support::seed_logout(&mut seed).await?;
                result
            })
            .await;
        for (name, id) in [
            ("ice-cube", 5908),
            ("remains", 3483),
            ("mechanical-remains", 9306),
        ] {
            steps
                .check(name, 40, async {
                    if id == 9306 {
                        let mut seed = connect_world(clients, 0xa4).await?;
                        let result = character_prep::grant_item(&seed, 9582, 1).await;
                        harness_support::seed_logout(&mut seed).await?;
                        result?;
                    }
                    let mut client = connect_world(clients, 0xa4).await?;
                    let result = remains(&mut client, id).await;
                    let logout = harness_support::seed_logout(&mut client).await;
                    result?;
                    logout
                })
                .await;
        }
    }
    let Some((world, sites, npcs)) = steps
        .check("map", 100, async {
            let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
            let world = full_row_w02::lever_world(clients)?;
            let sites = locate(world, &bytes, cases)?;
            Ok((world, sites, served_walk(&bytes)?.npcs))
        })
        .await
    else {
        return;
    };
    steps
        .check("bluebear", 45, sail(clients, world, &npcs))
        .await;
    for (name, at, shiny) in [
        ("stone-refused", pos(32360, 31781, 9), false),
        ("stone-thais", pos(32369, 32241, 7), false),
        ("refine", pos(32369, 32241, 7), true),
    ] {
        steps.check(name, 23, stone(clients, name, at, shiny)).await;
    }
    for (&case, site) in cases.iter().zip(sites) {
        let name = case.0;
        steps
            .check(
                name,
                if name.starts_with("follow-") {
                    65
                } else if name.starts_with("lever-") {
                    18
                } else {
                    25
                },
                async {
                    let site = site.ok_or_else(|| {
                        format!(
                            "{name}: expected {:?} beside public square, none found",
                            case.1
                        )
                    })?;
                    if name == "lock-pick" {
                        let mut seed = connect_world(clients, 0xa4).await?;
                        let result = character_prep::grant_item(&seed, 7889, 1).await;
                        harness_support::seed_logout(&mut seed).await?;
                        result?;
                    }
                    prepare(clients, name).await?;
                    let home = if matches!(case.3, Home) {
                        Some(character_prep::home_temple(clients, 1, world).await?)
                    } else {
                        None
                    };
                    character_prep::place_released_character(clients, 1, ROW, site.stand, name)
                        .await?;
                    if name.starts_with("follow-") {
                        return follow(clients, world, site, case).await;
                    }
                    let mut client = connect_world(clients, 0xa4).await?;
                    let result = play(&mut client, world, site, case, home).await;
                    let logout = harness_support::seed_logout(&mut client).await;
                    result.map_err(|e| format!("{name} expected {case:?}, saw {e}"))?;
                    logout
                },
            )
            .await;
        if name == "ape-cask" {
            steps
                .check("cask-reverts", 210, async {
                    let site = site.ok_or("expected cask, absent")?;
                    character_prep::place_released_character(
                        clients,
                        1,
                        ROW,
                        site.stand,
                        "cask reversion",
                    )
                    .await?;
                    let mut client = connect_world(clients, 0xa4).await?;
                    let result = reversion(&mut client, site).await;
                    let logout = harness_support::seed_logout(&mut client).await;
                    result?;
                    logout
                })
                .await;
        }
    }
    steps
        .check("reward-login", 350, async {
            let (accounts, characters) =
                character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_P06_ACCOUNT")]).await?;
            let fresh = SeamClients {
                accounts: &accounts,
                characters: &characters,
                ..*clients
            };
            character_prep::declare_seeded(
                ROW,
                "supplied boss knight and Faceless Bane lever",
                "earn a reward for the next login",
            );
            reward(&fresh, world).await
        })
        .await;
}

async fn stone(clients: &SeamClients<'_>, name: &str, at: TilePos, shiny: bool) -> TestResult {
    character_prep::place_released_character(clients, 1, ROW, at, name).await?;
    let mut client = connect_world(clients, 0xa4).await?;
    let result = use_stone(&mut client, name, at, shiny).await;
    harness_support::seed_logout(&mut client).await?;
    result
}

async fn use_stone(
    client: &mut DevClientSession,
    name: &str,
    at: TilePos,
    shiny: bool,
) -> TestResult {
    let from = client.world_spatial().actor_position;
    full_row_a17::require(tile(from)? == at, (name, "expected", at, "seen", from))?;
    let basis = spatial_basis::current(client)?;
    let id = if shiny { 10310 } else { 16277 };
    let stone = full_row_w19b::handle(client, id)?;
    let (target, use_with_map_item) = if shiny {
        (
            UseTarget::Item(full_row_w19b::handle(client, 3456)?),
            Some(MapUseTarget::Item(stone)),
        )
    } else {
        (UseTarget::Item(stone), None)
    };
    let payload = encode_item_use_intent(&UseIntent {
        target,
        use_with: None,
        use_with_map_item,
        use_with_position: None,
    })
    .map_err(|e| format!("{name} intent {e:?}"))?;
    let (expected, cues) = if shiny {
        (at, vec![Cue::EffectAt(from, 4)])
    } else if name == "stone-refused" {
        (at,vec![Cue::EffectAt(from,3),Cue::TextAs("advance".into(),"Try to move more to the center of a temple to use the spiritual energy for a teleport.".into())])
    } else {
        let dest = pos(32210, 32300, 6);
        (
            dest,
            vec![
                Cue::EffectAt(from, 11),
                Cue::EffectAt(basis.position(dest), 11),
            ],
        )
    };
    client.service_liveness(Duration::from_millis(200)).await?;
    let mut seen = Seen::start(client);
    let reply = character_prep::use_payload_unless_busy(client, &payload).await?;
    seen.watch(client, Duration::from_millis(500)).await?;
    let result = seen.require(client, Duration::from_secs(2), &cues).await;
    let landed = tile(client.world_spatial().actor_position)?;
    let present = client
        .inventory()
        .ok_or("expected inventory, absent")?
        .entries
        .iter()
        .any(|i| i.handle == stone);
    if result.is_err() || landed != expected || present == shiny {
        return Err(format!("{name} expected {expected:?} {cues:?} retained={}, saw {landed:?} {seen:?} retained={present} status={:?}",!shiny,reply.status).into());
    }
    Ok(())
}

// data/scripts/movements/closing_door.lua checks the second player independently.
async fn follow(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    site: Site,
    case: Case,
) -> TestResult {
    let (accounts, characters) =
        character_prep::dedicated_slots(clients, &[(0, "NODE_BOOT_P07_ACCOUNT")]).await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let at = site.object.at;
    let nearby = character_prep::nearby_start(world, at, |p| {
        p != site.stand && full_row_a17::within(p, at, 1) && world.facts().house_id(p).is_none()
    })
    .ok_or("expected second public door approach, none found")?;
    let open = if case.0 == "follow-quest" {
        character_prep::seed_quest_track(
            clients,
            0,
            "oteryn:quest.the_white_raven_monastery_quest",
            "oteryn:quest-progress/quest/u7_24/the_white_raven_monastery/door",
            1,
        )
        .await?;
        QUEST_DOORS
            .iter()
            .find(|p| p.0 == site.object.appearance)
            .ok_or("expected quest door, absent")?
            .1
    } else {
        character_prep::prepare_build(clients, 0, 100, "knight").await?;
        1647
    };
    character_prep::place_released_character(clients, 0, ROW, nearby, case.0).await?;
    let mut guest = connect_world(clients, 0xa4).await?;
    let result =
        full_e2ef4::keep_alive(&mut guest, open_for_guest(clients, world, site, open)).await;
    let result = match result {
        Ok(()) if pose(&mut guest, site.object).map(|p| p.1) != Some(open) => Err(format!(
            "{} expected open {open}, saw {:?}",
            case.0,
            pose(&mut guest, site.object)
        )
        .into()),
        Ok(()) => play(&mut guest, world, site, case, None).await,
        Err(e) => Err(e),
    };
    let logout = harness_support::seed_logout(&mut guest).await;
    result?;
    logout
}

async fn open_for_guest(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    site: Site,
    open: u16,
) -> TestResult {
    let mut partner = connect_character(clients, 0xa5, 0).await?;
    partner.service_liveness(Duration::from_millis(200)).await?;
    let mut seen = Seen::start(&mut partner);
    let answer = use_once(&mut partner, world, site.object, 0, &mut seen).await?;
    seen.watch(&mut partner, Duration::from_millis(600)).await?;
    let landed = tile(partner.world_spatial().actor_position)?;
    let sprite = pose(&mut partner, site.object);
    harness_support::seed_logout(&mut partner).await?;
    full_row_a17::require(
        landed == site.object.at && sprite.map(|p| p.1) == Some(open),
        (
            "partner expected door and sprite",
            site.object.at,
            open,
            "saw",
            landed,
            sprite,
            seen,
            answer,
        ),
    )
}

// data/scripts/actions/tools/watering_can.lua. Use the transformed item to
// identify the roll, independently of its speech. Reject every other result.
const GROW: &str = "Your plant has grown to the next stage!";
const WATER: &str = "You watered your plant.";
const ENOUGH: &str = "Your plant doesn't need water.";
const POOL: &[u16] = &[331, 333, 335, 337, 9069, 9073];
type Change = (&'static str, u32, u16, &'static [u16], u16, u32);
const CHANGES: &[Change] = &[
    ("empty-pot", 650, 306, &[], 306, 0),
    ("watered-pot", 650, 321, &[], 321, 0),
    ("seed-pot", 650, 316, POOL, 321, 2),
    ("withered", 650, 325, &[], 331, 2),
    ("dry-one", 650, 324, &[329], 316, 2),
    ("dry-two", 650, 329, POOL, 321, 2),
    ("wilting", 650, 330, POOL, 316, 2),
    ("winterblossom", 650, 14031, &[14029], 14030, 2),
    ("thirsty", 650, 332, &[339], 331, 2),
    ("saw", 3461, 5901, &[], 9114, 3),
    ("file", 27270, 27261, &[], 27264, 15),
];

async fn carried(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some((accounts, characters)) = steps
        .check(
            "gardener",
            25,
            character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_P07_ACCOUNT")]),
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
        ROW,
        "watering can, staged plants, saw, log, file, key fragment",
        "exercise each carried transformation in one use",
    );
    for (name, items) in [
        ("garden-kit", &[306, 316, 321, 324, 325, 329, 330, 650][..]),
        ("craft-kit", &[332, 3461, 5901, 14031, 27261, 27270][..]),
    ] {
        steps
            .check(name, 30, async {
                let mut seed = connect_world(clients, 0xa4).await?;
                let kit = items.iter().map(|&id| (id, 1)).collect::<Vec<_>>();
                let result = character_prep::grant_items(&seed, &kit).await;
                harness_support::seed_logout(&mut seed).await?;
                result
            })
            .await;
    }
    for &change in CHANGES {
        steps
            .check(change.0, 22, async {
                let mut client = connect_world(clients, 0xa4).await?;
                let result = transform(&mut client, change).await;
                let logout = harness_support::seed_logout(&mut client).await;
                result?;
                logout
            })
            .await;
    }
}

fn counts(client: &DevClientSession) -> TestResult<BTreeMap<u16, u64>> {
    let mut counts = BTreeMap::new();
    for item in &client
        .inventory()
        .ok_or("expected inventory, absent")?
        .entries
    {
        *counts.entry(item.appearance_id).or_default() += u64::from(item.count.get());
    }
    Ok(counts)
}

async fn transform(client: &mut DevClientSession, change: Change) -> TestResult {
    let (name, tool, id, grown, other, effect) = change;
    let before = counts(client)?;
    let start = client.world_spatial().actor_position;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(full_row_w19b::handle(client, tool)?),
        use_with: None,
        use_with_position: None,
        use_with_map_item: Some(MapUseTarget::Item(full_row_w19b::handle(
            client,
            u32::from(id),
        )?)),
    })
    .map_err(|e| format!("{name} intent {e:?}"))?;
    client.service_liveness(Duration::from_millis(200)).await?;
    let mut seen = Seen::start(client);
    let answer = character_prep::use_payload_unless_busy(client, &payload).await?;
    seen.watch(client, Duration::from_millis(750)).await?;
    let after = counts(client)?;
    let advanced = grown
        .iter()
        .copied()
        .find(|item| after.get(item) > before.get(item));
    let mut expected = before.clone();
    let count = expected
        .get_mut(&id)
        .ok_or_else(|| format!("{name} expected {id}, saw {before:?}"))?;
    *count = count.checked_sub(1).ok_or("empty stack")?;
    if *count == 0 {
        expected.remove(&id);
    }
    *expected.entry(advanced.unwrap_or(other)).or_default() += 1;
    let mut cues = Vec::new();
    if tool == 650 {
        let words = match id {
            306 => "You should plant some seeds first.",
            321 => ENOUGH,
            325 => "You finally remembered to water your plant and it recovered.",
            _ if advanced.is_some() => GROW,
            316 => ENOUGH,
            _ => WATER,
        };
        cues.push(Cue::TextAs("local:MonsterSay".into(), words.into()));
    }
    if effect != 0 {
        cues.push(Cue::Effect(effect));
    }
    let result = seen.require(client, Duration::from_secs(2), &cues).await;
    let at = client.world_spatial().actor_position;
    if result.is_err()
        || at != start
        || expected != after
        || answer.status != CommandStatus::Accepted
    {
        return Err(format!(
            "{name} expected {start:?} {cues:?} {expected:?}, saw {at:?} {seen:?} {after:?} {:?}",
            answer.status
        )
        .into());
    }
    Ok(())
}

// actions/tools/skinning.lua. The item changes distinguish the random outcomes.
async fn skinning(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some((accounts, characters)) = steps
        .check(
            "skinner",
            25,
            character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_P07_ACCOUNT")]),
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
        ROW,
        "skinning tools, staged corpses, Blood Brothers and rabbit mission",
        "each stage should be testable without a rare drop",
    );
    for (name, kit) in [
        (
            "knife-kit",
            &[4012, 4301, 5908, 5942, 5969, 6017, 8109, 10426][..],
        ),
        ("wood-kit", &[11339][..]),
    ] {
        steps
            .check(name, 34, async {
                let mut seed = connect_world(clients, 0xa4).await?;
                let items = kit.iter().map(|&i| (i, 1)).collect::<Vec<_>>();
                let result = character_prep::grant_items(&seed, &items).await;
                harness_support::seed_logout(&mut seed).await?;
                result
            })
            .await;
    }
    for (name, id, mission) in [
        ("unsupported", 4012, 0),
        ("fresh-rabbit", 6017, 0),
        ("rabbit", 4301, 0),
        ("minotaur", 5969, 0),
        ("bowl", 11339, 0),
        ("marble", 10426, 0),
        ("Boreth", 8109, 7),
        ("Lersatio", 8109, 8),
        ("Marziel", 8109, 9),
        ("Arthei", 8109, 10),
    ] {
        steps
            .check(name, 32, skin_case(clients, name, id, mission))
            .await;
    }
}

async fn skin_case(clients: &SeamClients<'_>, name: &str, id: u16, mission: u16) -> TestResult {
    if mission > 0 {
        character_prep::seed_quest_track(
            clients,
            1,
            "oteryn:quest.blood_brothers_quest",
            &format!("oteryn:quest-progress/quest/u8_4/blood_brothers/mission{mission:02}"),
            1,
        )
        .await?;
    } else if id == 4301 {
        let track = "oteryn:quest-progress/crystalserver/quest/u8_7/rottin_wood_and_the_married_men/mission01";
        character_prep::seed_quest_track(
            clients,
            1,
            "oteryn:quest.rottin_wood_and_the_married_men_quest",
            track,
            1,
        )
        .await?;
    }
    let mut client = connect_world(clients, 0xa4).await?;
    let result = skin(&mut client, name, id, mission).await;
    let logout = harness_support::seed_logout(&mut client).await;
    result?;
    logout
}

async fn skin(client: &mut DevClientSession, name: &str, id: u16, mission: u16) -> TestResult {
    let start = client.world_spatial().actor_position;
    let before = counts(client)?;
    let knife = if mission == 0 { 5908 } else { 5942 };
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(full_row_w19b::handle(client, knife)?),
        use_with: None,
        use_with_position: None,
        use_with_map_item: Some(MapUseTarget::Item(full_row_w19b::handle(
            client,
            u32::from(id),
        )?)),
    })
    .map_err(|e| format!("{name} target {e:?}"))?;
    client.service_liveness(Duration::from_millis(200)).await?;
    let mut seen = Seen::start(client);
    let reply = character_prep::use_payload_unless_busy(client, &payload).await?;
    if let Ok((_, Some(detail))) =
        oteryn_protocol_oteryn::refusal_detail::split_refusal_detail(&reply.payload)
    {
        seen.answered(detail.reference_message());
    }
    seen.watch(client, Duration::from_millis(750)).await?;
    let after = counts(client)?;
    let gain = |key: u16| {
        after
            .get(&key)
            .copied()
            .unwrap_or_default()
            .saturating_sub(before.get(&key).copied().unwrap_or_default())
    };
    let mut expected = before.clone();
    let mut cues = Vec::new();
    let say = |s: &str| Cue::TextAs("local:MonsterSay".into(), s.into());
    let result_item = match id {
        4012 => {
            cues.push(Cue::Text("Sorry, not possible.".into()));
            None
        }
        6017 => {
            cues.push(say(
                "You have to wait a bit before you can skin this animal.",
            ));
            None
        }
        4301 => {
            let feet = gain(12172);
            let words = match feet {
                0 => {
                    "Your attempt to skin the rabbit failed. None of the rabbit's feet are in an acceptable condition to create a lucky charm."
                }
                1 => "You successfully gathered a rabbit's foot in excellent condition.",
                2 => "You successfully gathered two rabbit's feet in excellent condition.",
                _ => return Err(format!("rabbit expected 0..2 feet, saw {feet}").into()),
            };
            cues.push(say(words));
            if feet > 0 {
                expected.insert(12172, feet);
            }
            Some(4302)
        }
        5969 => {
            let success = gain(5878) == 1;
            cues.push(Cue::EffectAt(start, if success { 15 } else { 4 }));
            if success {
                expected.insert(5878, 1);
            }
            Some(4012)
        }
        11339 => {
            cues.push(say("You carve a solid bowl of the chunk of wood."));
            Some(11331)
        }
        10426 => {
            cues.push(Cue::Effect(10));
            expected.remove(&id);
            if let Some(figurine) = (10427..=10429).find(|&i| gain(i) == 1) {
                expected.insert(figurine, 1);
            } else {
                cues.push(say(
                    "Your attempt at shaping that marble rock failed miserably.",
                ));
            }
            None
        }
        _ => {
            expected.insert(8710 + mission, 1);
            cues.push(Cue::TextAs("advance".into(),format!("You got some ounces of {name}'s dust. This should be enough proof that you killed him.")));
            cues.push(Cue::EffectAt(start, 15));
            None
        }
    };
    if let Some(next) = result_item {
        expected.remove(&id);
        *expected.entry(next).or_default() += 1;
    }
    let result = seen.require(client, Duration::from_secs(2), &cues).await;
    let landed = client.world_spatial().actor_position;
    if result.is_err() || expected != after || start != landed {
        return Err(format!("{name} expected {expected:?} {cues:?} at {start:?}, saw {after:?} {seen:?} at {landed:?}").into());
    }
    Ok(())
}

async fn reversion(client: &mut DevClientSession, site: Site) -> TestResult {
    let at = spatial_basis::current(client)?.position(site.object.at);
    let mut seen = Seen::start(client);
    let before = pose(client, site.object);
    full_row_a17::require(
        before.map(|p| p.1) == Some(3134),
        ("expected opened cask 3134, saw", before),
    )?;
    let result = seen
        .require(client, Duration::from_secs(185), &[Cue::EffectAt(at, 15)])
        .await;
    seen.watch(client, Duration::from_millis(400)).await?;
    let after = pose(client, site.object);
    let landed = tile(client.world_spatial().actor_position)?;
    full_row_a17::require(
        result.is_ok() && after.map(|p| p.1) == Some(4848) && landed == site.stand,
        (
            "expected green effect and cask 4848",
            at,
            site.stand,
            "seen",
            after,
            landed,
            seen,
        ),
    )
}
async fn personal(client: &mut DevClientSession, claw: bool) -> TestResult {
    use oteryn_protocol_oteryn::{item_view::EquipmentSlot, world_clock};
    let ring = |client: &DevClientSession| {
        client
            .inventory()?
            .equipment
            .iter()
            .find(|e| e.slot == EquipmentSlot::Ring)
            .map(|e| e.item)
    };
    let handle = if claw {
        let key = provisioning::item_reference(&provisioning::item_index()?, 9392)?;
        full_row_c02::equip(client, key, EquipmentSlot::Ring).await?;
        ring(client).ok_or("expected worn claw, absent")?.handle
    } else {
        full_row_w19b::handle(client, 2445)?
    };
    client.service_liveness(Duration::from_millis(200)).await?;
    let mut seen = Seen::start(client);
    let at = client.world_spatial().actor_position;
    let snapshot = client
        .session_mut()
        .gated_snapshot(world_clock::STATE_DOMAIN_WORLD_CLOCK)
        .ok_or("expected world clock, absent")?;
    let minute = world_clock::decode_world_clock(&snapshot.payload)
        .map_err(|e| format!("world clock: {e:?}"))?
        .tibian_minute;
    let (reply, _, _) =
        character_prep::use_item_unless_busy(client, handle, Duration::from_secs(5)).await?;
    seen.watch(client, Duration::from_millis(500)).await?;
    let cues = if claw {
        match ring(client).map(|entry| entry.appearance_id) {
            Some(9394) => vec![Cue::EffectAt(at, 15)],
            Some(9395) => vec![
                Cue::EffectAt(at, 14),
                Cue::TextAs(
                    "advance".into(),
                    "You are cursed by The Noxious Spawn!".into(),
                ),
            ],
            shown => {
                return Err(format!("claw expected 9394 or 9395, saw {shown:?} {seen:?}").into());
            }
        }
    } else {
        vec![Cue::TextAs(
            "advance".into(),
            format!("The time is {}:{:02}.", minute / 60, minute % 60),
        )]
    };
    let result = seen.require(client, Duration::from_secs(2), &cues).await;
    let landed = client.world_spatial().actor_position;
    full_row_a17::require(
        result.is_ok() && at == landed && reply.status == CommandStatus::Accepted,
        ("expected", cues, at, "saw", seen, landed, reply.status),
    )
}

// The unowned elemental is eligible for fishing. Crystal continues into the
// ordinary non-ice cast after a successful loot roll, but returns on rubbish.
async fn remains(client: &mut DevClientSession, tool: u32) -> TestResult {
    let start = client.world_spatial().actor_position;
    let mut expected = counts(client)?;
    let id: u16 = if tool == 5908 { 7441 } else { 9582 };
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(full_row_w19b::handle(client, tool)?),
        use_with: None,
        use_with_position: None,
        use_with_map_item: Some(MapUseTarget::Item(full_row_w19b::handle(
            client,
            u32::from(id),
        )?)),
    })
    .map_err(|e| format!("tool {tool}: {e:?}"))?;
    client.service_liveness(Duration::from_millis(200)).await?;
    let mut seen = Seen::start(client);
    let reply = character_prep::use_payload_unless_busy(client, &payload).await?;
    seen.watch(client, Duration::from_millis(800)).await?;
    let observed = counts(client)?;
    let mut cues = Vec::new();
    let count = expected
        .get_mut(&id)
        .ok_or("expected staged item, absent")?;
    *count = count.checked_sub(1).ok_or("empty staged item")?;
    if *count == 0 {
        expected.remove(&id);
    }
    if tool == 5908 {
        cues.push(Cue::Effect(10));
        if observed.get(&7442) > expected.get(&7442) {
            *expected.entry(7442).or_default() += 1;
        } else {
            cues.push(Cue::TextAs(
                "local:MonsterSay".into(),
                "The attempt of sculpting failed miserably.".into(),
            ));
        }
    } else {
        *expected.entry(9583).or_default() += 1;
        cues.push(Cue::Effect(54));
        if let Some(reward) = [3026, 3029, 3032, 281, 282, 9303]
            .into_iter()
            .find(|id| observed.get(id) > expected.get(id))
        {
            *expected.entry(reward).or_default() += 1;
            cues.push(Cue::Effect(2));
        } else {
            cues.push(Cue::TextAs(
                "local:MonsterSay".into(),
                "There was just rubbish in it.".into(),
            ));
        }
    }
    let result = seen.require(client, Duration::from_secs(2), &cues).await;
    let landed = client.world_spatial().actor_position;
    if result.is_err()
        || expected != observed
        || landed != start
        || reply.status != CommandStatus::Accepted
    {
        return Err(format!("{tool} on {id}: expected {expected:?} {cues:?} at {start:?}, saw {observed:?} {seen:?} at {landed:?} {:?}",reply.status).into());
    }
    Ok(())
}
