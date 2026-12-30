//! Slice. Use the Ghostlands switches on the pinned map, then check the
//! premature audience and rewards separately.
//! No character is given any seal, door flag or quest completion.
use super::{
    TestResult,
    classic_quests_fixtures::{talk, talk_expecting},
    quest_catalogue_chests_fixtures as chests,
    quest_world_callbacks_fixtures::callback,
    the_way_of_the_monk_journey_fixtures::{self, Journey},
};
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::{classic_talk::QUEEN, world_callbacks::Position};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition, world_object::UseDisposition, world_spatial::StepDirection,
};
use std::time::Instant;

const QUEST: &str = "oteryn:quest.the_queen_of_the_banshees_quest";
// Crystal lib/quests/the_queen_of_the_banshees.lua:3-10. Verify the
// remote wall for each switch independently of the authored script.
const SWITCHES: [(&str, Position); 2] = [
    (
        "banshees-first-switch-30010",
        Position {
            x: 32259,
            y: 31891,
            floor: -10,
        },
    ),
    (
        "banshees-first-switch-30011",
        Position {
            x: 32259,
            y: 31890,
            floor: -10,
        },
    ),
];

const PEARL_GATES: [&str; 2] = ["banshees-second-pearl-32176", "banshees-second-pearl-32177"];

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
    let mut areas = vec![(RETURN_TILE.x, RETURN_TILE.y), (QUEEN_SITE.x, QUEEN_SITE.y)];
    for (name, wall) in SWITCHES {
        let p = callback(name)?.selector.position.ok_or("switch position")?;
        areas.extend([(p.x, p.y), (wall.x, wall.y)]);
    }
    for name in PEARL_GATES {
        let p = callback(name)?.selector.position.ok_or("pearl gate")?;
        areas.push((p.x, p.y));
    }
    the_way_of_the_monk_journey_fixtures::run("ghostlands_entry", QUEST, areas, entry)?;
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
    for (name, wall) in SWITCHES {
        let switch = callback(name)?;
        assert_eq!(switch.quest, QUEST);
        let p = switch.selector.position.ok_or("switch position")?;
        let map = j.owner.bundle_map().ok_or("Ghostlands map")?;
        let tile = map
            .overlay
            .base()
            .tile(p.x, p.y, p.floor)
            .ok_or("lever tile")?;
        let ordinal = super::qc_pinned_world::ordinal(tile, 2772, None)?;
        assert!(
            tile.unique(ordinal).is_none(),
            "expected a plain lever with a native selector"
        );
        assert_eq!(
            switch.selector.native.ok_or("native switch")?.ordinal,
            ordinal
        );
        let tile = map
            .overlay
            .base()
            .tile(wall.x, wall.y, wall.floor)
            .ok_or("magic wall tile")?;
        let index = super::qc_pinned_world::ordinal(tile, 2129, None)?;
        let key = oteryn_world_bundle::bundle::placement_key(wall.floor, wall.x, wall.y, index)
            .ok_or("magic wall key")?;
        assert!(!map.facts.base_hidden(key));
        j.seat(Position { y: p.y + 1, ..p }).await?;
        j.use_at(p, ordinal, UseDisposition::Committed).await?;
        assert!(
            j.owner
                .bundle_map()
                .ok_or("Ghostlands map")?
                .facts
                .base_hidden(key)
        );
        assert!(j.journal().await?.is_none());
    }
    // Separately reach the hall beyond the two walls. Walking past
    // the pick spot returns the player without awarding the Hidden Seal.
    let back = callback("banshees-first-seal-return")?;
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

    // Visit each entrance without placing either pearl on the pedestals.
    for name in PEARL_GATES {
        let gate = callback(name)?;
        assert_eq!(gate.quest, QUEST);
        let p = gate.selector.position.ok_or("pearl gate")?;
        let origin = Position { y: p.y + 1, ..p };
        j.seat(origin).await?;
        j.advance_clock(2)?;
        j.step(StepDirection::North).await?;
        assert_eq!(j.position().await?, origin);
        assert!(j.journal().await?.is_none());
    }

    j.seat(Position {
        y: QUEEN_SITE.y + 1,
        ..QUEEN_SITE
    })
    .await?;
    let [queen] =
        super::questl2_fixture::install_at(&j.owner, &j.admitted, [QUEEN], [QUEEN_SITE]).await?;
    talk(&mut j.owner, &j.admitted, queen, 101, "hi").await?;
    talk(&mut j.owner, &j.admitted, queen, 102, "seventh seal").await?;
    let refused = talk_expecting(
        &mut j.owner,
        &j.admitted,
        queen,
        103,
        "yes",
        NpcIntentDisposition::Rejected,
    )
    .await?;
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
