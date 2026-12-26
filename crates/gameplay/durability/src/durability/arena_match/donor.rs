//! Crystal ff7ede59 data-global/lib/quests/svargrond_arena.lua and
//! data-global/startup/tables/chest.lua:2307-2419; Canary 99902524 agrees.
pub const FEES: [u64; 3] = [1_000, 5_000, 10_000];
pub const PIT_SECONDS: u32 = oteryn_protocol_oteryn::arena::SVARGROND_PIT_SECONDS as u32;
pub const CENTERS: [(i32, i32); 10] = [
    (32210, 31098),
    (32196, 31098),
    (32182, 31098),
    (32168, 31098),
    (32175, 31084),
    (32189, 31084),
    (32203, 31084),
    (32196, 31070),
    (32182, 31070),
    (32189, 31057),
];
pub const KICK: (i32, i32, i16) = (32251, 31098, 6);
pub const REWARD_ROOM: (i32, i32, i16) = (32222, 31080, 6);
/// The fixed Svargrond quest roster for Greenhorn, Scrapper and Warlord.
/// TibiaWiki BR revision 445729 confirms tier membership. The pinned Canary
/// and Crystal arena tables agree on pit order.
pub const OPPONENTS: [[&str; 10]; 3] = [
    [
        "frostfur",
        "bloodpaw",
        "bovinus",
        "achad",
        "colerian_the_barbarian",
        "the_hairy_one",
        "axeitus_headbanger",
        "rocky",
        "cursed_gladiator",
        "orcus_the_cruel",
    ],
    [
        "avalanche",
        "kreebosh_the_exile",
        "the_dark_dancer",
        "the_hag",
        "slim",
        "grimgor_guteater",
        "drasilla",
        "spirit_of_earth",
        "spirit_of_water",
        "spirit_of_fire",
    ],
    [
        "webster",
        "darakan_the_executioner",
        "norgle_glacierbeard",
        "the_pit_lord",
        "svoren_the_mad",
        "the_masked_marauder",
        "gnorre_chyllson",
        "fallen_mooh_tah_master_ghar",
        "deathbringer",
        "the_obliverator",
    ],
];

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reward {
    pub root: u16,
    pub contents: Vec<(u16, u32)>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RankPrizes {
    bag: Reward,
    backpack: Reward,
    weapons: [u16; 3],
    trophy: u16,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Prizes {
    ranks: [RankPrizes; 3],
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static PRIZES: std::sync::LazyLock<Prizes> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/encounters/arenas/svargrond-rewards.json"
    ))
    .expect("invalid encounters/arenas/svargrond-rewards.json")
});

#[test]
fn loads_prizes() {
    assert!(PRIZES.ranks.iter().all(|rank| {
        [&rank.bag, &rank.backpack].iter().all(|reward| {
            reward.root != 0
                && !reward.contents.is_empty()
                && reward
                    .contents
                    .iter()
                    .all(|&(id, count)| id != 0 && (1..=100).contains(&count))
        }) && !rank.weapons.contains(&0)
            && rank.trophy != 0
    }));
}

pub fn reward(rank: u8, category: u8, choice: u8) -> Option<Reward> {
    if !(1..=3).contains(&rank)
        || !(1..=4).contains(&category)
        || !(1..=if category == 3 { 3 } else { 1 }).contains(&choice)
    {
        return None;
    }
    let prizes = &PRIZES.ranks[usize::from(rank - 1)];
    let root = match category {
        1 => return Some(prizes.bag.clone()),
        2 => return Some(prizes.backpack.clone()),
        3 => prizes.weapons[usize::from(choice - 1)],
        4 => prizes.trophy,
        _ => return None,
    };
    Some(Reward {
        root,
        contents: Vec::new(),
    })
}

/// Claim-mask bits of the three reward-room chest prizes (categories 1..=3): a difficulty gives
/// one of them (Crystal bd77467 `data-global/scripts/actions/system/quest_reward_common.lua:
/// 268-298`). The trophy (category 4) is separate.
const CHEST_PRIZES: u8 = 0b0111;

/// Whether `category` (1..=4) of a difficulty with claim mask `claimed` can no longer be claimed.
/// A mask written before the one-prize rule can hold several chest bits and stays closed.
pub fn claim_closed(claimed: u8, category: u8) -> bool {
    let bit = 1 << (category - 1);
    let closes = if bit & CHEST_PRIZES != 0 {
        CHEST_PRIZES
    } else {
        bit
    };
    claimed & closes != 0
}

pub fn claim_key(rank: u8, category: u8) -> String {
    format!("oteryn:reward.svargrond-arena.{rank}.{category}")
}

pub const ACHIEVEMENTS: [&str; 3] = [
    "oteryn:achievement/greenhorn",
    "oteryn:achievement/scrapper",
    "oteryn:achievement/warlord_of_svargrond",
];

#[cfg(test)]
mod tests {
    use super::claim_closed;

    #[test]
    fn one_chest_prize_per_difficulty_and_a_separate_trophy() {
        for claimed in 0..16_u8 {
            for category in 1..=3 {
                assert_eq!(
                    claim_closed(claimed, category),
                    claimed & 0b0111 != 0,
                    "mask {claimed} category {category}"
                );
            }
            assert_eq!(
                claim_closed(claimed, 4),
                claimed & 0b1000 != 0,
                "mask {claimed} trophy"
            );
        }
    }
}
