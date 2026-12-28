//! Slice. The Ghostlands wall levers have no live quest callback. Probe them
//! on the pinned map, then check the premature audience and rewards separately.
//! No character is given any seal, door flag or quest completion.
use super::{
    TestResult,
    classic_quests_fixtures::talk,
    quest_catalogue_chests_fixtures as chests,
    the_way_of_the_monk_journey_fixtures::{self, Journey},
};
use oteryn_gameplay_quests::quest::{classic_talk::QUEEN, world_callbacks::Position};
use oteryn_protocol_oteryn::{world_object::UseDisposition, world_spatial::StepDirection};
use std::time::Instant;

const QUEST: &str = "oteryn:quest.the_queen_of_the_banshees_quest";
// Crystal 201189f8 startup/tables/lever.lua:805-812. There is no selector
// position in the live callback catalogue for either of these UIDs.
const SWITCHES: [Position; 2] = [
    Position {
        x: 32315,
        y: 31910,
        floor: -12,
    },
    Position {
        x: 32212,
        y: 31888,
        floor: -12,
    },
];

// Crystal startup/tables/tile.lua:887-893 and the published NPC placement
// content/world/npc-placements/placements-01000-01201.json.
const RETURN_TILE: Position = Position {
    x: 32266,
    y: 31898,
    floor: -12,
};
const QUEEN_SITE: Position = Position {
    x: 32260,
    y: 31866,
    floor: -14,
};

#[test]
fn ghostlands_entry_and_reward_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    the_way_of_the_monk_journey_fixtures::run(
        "ghostlands_entry",
        QUEST,
        SWITCHES
            .into_iter()
            .chain([RETURN_TILE, QUEEN_SITE])
            .map(|p| (p.x, p.y))
            .collect(),
        entry,
    )?;
    // Isolated USE, refusal and replay probes, not access through the sealed doors.
    let rewards: Vec<_> = chests::cases()?
        .into_iter()
        .filter(|c| {
            c.claim
                .starts_with("oteryn:reward-claim.quest.u7_2.the_queen_of_the_banshees.reward.")
        })
        .collect();
    let mut items: Vec<_> = rewards
        .iter()
        .map(|c| (c.root.as_str(), c.quantity))
        .collect();
    items.sort_unstable();
    // Fandom quest infobox, Crystal startup/tables/chest.lua.
    assert_eq!(
        items,
        [
            ("oteryn:item.tibia.i3035", 100),
            ("oteryn:item.tibia.i3049", 1),
            ("oteryn:item.tibia.i3079", 1),
            ("oteryn:item.tibia.i3081", 1),
            ("oteryn:item.tibia.i3281", 1),
            ("oteryn:item.tibia.i3428", 1),
        ]
    );
    chests::execute(rewards)?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED ghostlands_entry_and_reward_slice duration={:?}",
        start.elapsed()
    );
    Ok(())
}

async fn entry(j: &mut Journey<'_, '_, '_>) -> TestResult {
    assert!(j.journal().await?.is_none());
    for p in SWITCHES {
        let map = j.owner.bundle_map().ok_or("Ghostlands map")?;
        let tile = map
            .overlay
            .base()
            .tile(p.x, p.y, p.floor)
            .ok_or("lever tile")?;
        let ordinal = super::qc_pinned_world::ordinal(tile, 2772, None)?;
        assert!(
            tile.unique(ordinal).is_none(),
            "expected unbound Ghostlands lever"
        );
        j.seat(Position { y: p.y + 1, ..p }).await?;
        j.use_at(p, ordinal, UseDisposition::NothingToUse).await?;
        assert!(j.journal().await?.is_none());
    }
    // Separately reach the hall beyond the blocked walls. Walking past
    // the pick spot returns the player without awarding the Hidden Seal.
    let back = super::quest_world_callbacks_fixtures::callback("banshees-first-seal-return")?;
    assert_eq!(back.quest, QUEST);
    j.seat(Position {
        y: RETURN_TILE.y - 1,
        ..RETURN_TILE
    })
    .await?;
    j.advance_clock(2)?;
    j.step(StepDirection::South).await?;
    assert_eq!(j.position().await?, back.teleport.ok_or("hall return")?);
    assert!(j.journal().await?.is_none());

    j.seat(Position {
        y: QUEEN_SITE.y + 1,
        ..QUEEN_SITE
    })
    .await?;
    let [queen] =
        super::questl2_fixture::install_at(&j.owner, &j.admitted, [QUEEN], [QUEEN_SITE]).await?;
    talk(&mut j.owner, &j.admitted, queen, 101, "hi").await?;
    talk(&mut j.owner, &j.admitted, queen, 102, "seventh seal").await?;
    let refused = talk(&mut j.owner, &j.admitted, queen, 103, "yes").await?;
    assert!(
        refused
            .iter()
            .any(|line| line.contains("not passed the seal of sacrifice")),
        "{refused:?}"
    );
    assert!(j.journal().await?.is_none());
    assert!(j.claim_keys().await?.is_empty());
    Ok(())
}
