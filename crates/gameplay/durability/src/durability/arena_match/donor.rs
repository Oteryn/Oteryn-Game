//! Crystal ff7ede59 data-global/lib/quests/svargrond_arena.lua and
//! data-global/startup/tables/chest.lua:2307-2419; Canary 99902524 agrees.
use oteryn_gameplay_domain::domain::const_json::ConstJson;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Prize {
    rank: u8,
    category: u8,
    roots: Vec<u16>,
    contents: Vec<(u16, u32)>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    #[serde(rename = "source")]
    _source: String,
    fees: [u64; 3],
    centers: [(i32, i32); 10],
    #[serde(borrow)]
    opponents: [[&'a str; 10]; 3],
    #[serde(borrow)]
    achievements: [&'a str; 3],
    rewards: [Prize; 12],
}

// Malformed embedded data is a build defect.
#[allow(clippy::expect_used)]
static DATA: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/encounters/arenas/svargrond.json"
    ))
    .expect("invalid embedded svargrond")
});

#[test]
fn embedded_rows_preserve_source_invariants() {
    assert_eq!(DATA.centers.len(), 10);
    assert!(
        DATA.centers
            .iter()
            .enumerate()
            .all(|(i, row)| !DATA.centers[..i].iter().any(|other| other == row))
    );
    assert!(DATA.fees.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(
        DATA.opponents
            .iter()
            .flatten()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        30
    );
    for r in &DATA.rewards {
        assert_eq!(r.roots.len(), if r.category == 3 { 3 } else { 1 });
    }
    assert_eq!(
        DATA.rewards
            .iter()
            .map(|r| (r.rank, r.category))
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        12
    );
}
pub static FEES: std::sync::LazyLock<[u64; 3]> = std::sync::LazyLock::new(|| DATA.fees);

pub const PIT_SECONDS: u32 = oteryn_protocol_oteryn::arena::SVARGROND_PIT_SECONDS as u32;
pub static CENTERS: std::sync::LazyLock<[(i32, i32); 10]> =
    std::sync::LazyLock::new(|| DATA.centers);

// Crystal ff7ede59 data-global/lib/quests/svargrond_arena.lua.
// Dispatch uses these coordinates by value in const contexts, so they are read at compile time.
const POINTS: [[i32; 3]; 2] = {
    let mut json = ConstJson::new(include_str!(
        "../../../../../../content/encounters/arenas/svargrond-exits.json"
    ));
    let mut points = [[0; 3]; 2];
    json.token(b'[');
    let mut point = 0;
    while point < points.len() {
        json.element(point);
        json.token(b'[');
        let mut axis = 0;
        while axis < points[point].len() {
            json.element(axis);
            let value = json.i128();
            assert!(value >= i32::MIN as i128 && value <= i32::MAX as i128);
            points[point][axis] = value as i32;
            axis += 1;
        }
        json.token(b']');
        point += 1;
    }
    json.token(b']');
    json.finish();
    points
};
const fn point(index: usize) -> (i32, i32, i16) {
    let [x, y, z] = POINTS[index];
    assert!(z >= 0 && z <= 15);
    let floor = z as i16;
    (x, y, floor)
}
#[test]
fn public_points_are_distinct_json_triples() -> Result<(), serde_json::Error> {
    let points: [[i32; 3]; 2] = serde_json::from_str(include_str!(
        "../../../../../../content/encounters/arenas/svargrond-exits.json"
    ))?;
    assert_eq!(points, POINTS);
    assert_eq!(
        points
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        2
    );
    Ok(())
}
pub const KICK: (i32, i32, i16) = point(0);
pub const REWARD_ROOM: (i32, i32, i16) = point(1);
/// The fixed Svargrond quest roster for Greenhorn, Scrapper and Warlord.
/// TibiaWiki BR revision 445729 confirms tier membership. The pinned Canary
/// and Crystal arena tables agree on pit order.
pub static OPPONENTS: std::sync::LazyLock<[[&'static str; 10]; 3]> =
    std::sync::LazyLock::new(|| DATA.opponents);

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
    let prize = DATA
        .rewards
        .iter()
        .find(|row| row.rank == rank && row.category == category)?;
    Some(Reward {
        root: *prize.roots.get(usize::from(choice - 1))?,
        contents: prize.contents.clone(),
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

pub static ACHIEVEMENTS: std::sync::LazyLock<[&'static str; 3]> =
    std::sync::LazyLock::new(|| DATA.achievements);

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
