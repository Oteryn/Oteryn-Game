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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reward {
    pub root: u16,
    pub contents: Vec<(u16, u32)>,
}

pub fn reward(rank: u8, category: u8, choice: u8) -> Option<Reward> {
    if !(1..=3).contains(&rank)
        || !(1..=4).contains(&category)
        || !(1..=if category == 3 { 3 } else { 1 }).contains(&choice)
    {
        return None;
    }
    let (root, contents): (u16, &[(u16, u32)]) = match (rank, category) {
        (1, 1) => (
            2856,
            &[(2995, 1), (6570, 1), (6574, 1), (6569, 10), (7377, 1)],
        ),
        (2, 1) => (2856, &[(6569, 10), (7375, 1), (6574, 1), (7183, 1)]),
        (3, 1) => (2856, &[(6569, 10), (6574, 1), (7372, 1), (5080, 1)]),
        (1, 2) => (7342, &[(7364, 100), (7365, 100)]),
        // A donor stack of 200 is delivered as two legal stacks of 100.
        (2, 2) => (
            7342,
            &[
                (7365, 100),
                (3450, 100),
                (3450, 100),
                (11605, 1),
                (11615, 1),
            ],
        ),
        (3, 2) => (
            7342,
            &[(11603, 1), (11609, 1), (7443, 1), (7440, 1), (6528, 100)],
        ),
        (1, 3) => ([7392, 7380, 7406][usize::from(choice - 1)], &[]),
        (2, 3) => ([7415, 7389, 7384][usize::from(choice - 1)], &[]),
        (3, 3) => ([7429, 7434, 7390][usize::from(choice - 1)], &[]),
        (1, 4) => (5807, &[]),
        (2, 4) => (5806, &[]),
        (3, 4) => (5805, &[]),
        _ => return None,
    };
    Some(Reward {
        root,
        contents: contents.to_vec(),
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
