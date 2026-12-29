//! Fandom's Orc Shaman Quest/Spoiler calls for a shovel. The retained Venore
//! entrance is already open. Exercise the tool and both descents on that map.
use super::TestResult;
use super::classic_quest_native_fixtures::{p, use_tool};
use super::mintwallin_cyclops_quest_journey_fixtures::{Journey, Route, cell, run_journey};
use super::quest_journey_document_fixtures::{Action, Document, load};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::StepDirection::{North, West};
use std::sync::OnceLock;
use std::time::Instant;

const NAME: &str = "orc_shaman_quest";
// Source region z07-x129-y125, immediately north of the spoiler's mapper pin.
const HOLE: oteryn_gameplay_quests::quest::world_callbacks::Position = p(33055, 32029, 7);

#[test]
fn orc_shaman_cave_to_chest() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, journey);
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn journey() -> TestResult {
    // Route borrows the validated quest key for the lifetime of the test binary.
    static DOCUMENT: OnceLock<Document> = OnceLock::new();
    DOCUMENT
        .set(load(NAME)?)
        .map_err(|_| "journey loaded twice")?;
    let doc = DOCUMENT.get().ok_or("validated Orc Shaman journey")?;
    let start = doc.start;
    let Some(Action::Claim(chest, ordinal)) = doc.steps.last().map(|step| &step.action) else {
        return Err("expected the Orc Shaman chest".into());
    };
    let target = cell(chest.x, chest.y, chest.floor);
    run_journey(
        Route {
            name: NAME,
            quest: &doc.quest,
            claim: "oteryn:reward-claim.kv.orcshaman",
            reward: ("oteryn:item.tibia.i2853", 1),
            bounds: [
                cell(HOLE.x, 32015, chest.floor),
                cell(chest.x, start.y, start.floor),
            ],
            start: cell(start.x, start.y, start.floor),
            ground_loot: &[],
            level: None,
            tools: &[
                ("oteryn:item.tibia.i3457", 1),
                ("oteryn:item.tibia.i3003", 1),
            ],
        },
        async |j: &mut Journey<'_, '_, '_>| {
            j.use_at(target, *ordinal, UseDisposition::TooFar).await?;
            j.checkpoint(false).await?;
            j.walk(&[West, West, North]).await?;
            j.assert_at(cell(HOLE.x + 1, HOLE.y, HOLE.floor)).await?;
            assert_eq!(
                use_tool(&mut j.owner, &mut j.admitted, 3457, HOLE, 0, 0).await?,
                UseDisposition::NothingToUse
            );
            j.walk(&[West]).await?;
            j.assert_at(cell(HOLE.x, HOLE.y, HOLE.floor - 1)).await?;
            j.checkpoint(false).await?;
            // The runner checks each STEP, the bag and all its children, then
            // refuses fresh claims both before and after a new login.
            super::quest_journey_runner_fixtures::exercise(&mut j.owner, &mut j.admitted, j.h, doc)
                .await?;
            j.checkpoint(true).await
        },
    )
}
