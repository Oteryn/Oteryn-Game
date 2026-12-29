//! The journey document starts just inside the Gate of Expertise.
use super::{
    TestResult,
    fixture::id,
    mintwallin_cyclops_quest_journey_fixtures::{Route, cell, run_journey},
    quest_journey_document_fixtures::{Action, Document, load},
    quest_journey_runner_fixtures::exercise,
    questpc6_fibula_route_fixtures::level,
};
use oteryn_protocol_oteryn::{world_object::UseDisposition, world_spatial::StepDirection};
use std::{sync::LazyLock, time::Instant};

const NAME: &str = "darashia_dragon_quest";

#[test]
fn expertise_gate_to_life_ring_once() -> TestResult {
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
    // Route borrows its quest and reward keys for the lifetime of the test process.
    static DOCUMENT: LazyLock<Result<Document, String>> =
        LazyLock::new(|| load(NAME).map_err(|error| error.to_string()));
    let doc = DOCUMENT.as_ref().map_err(String::as_str)?;
    assert!(doc.premium && doc.journey);
    let minimum = doc.level.ok_or("missing gate level")?;
    let [walk, claim] = doc.steps.as_slice() else {
        return Err("expected descent and corpse claim".into());
    };
    let (Action::Walk(target, 1), Action::Claim(body, _)) = (&walk.action, &claim.action) else {
        return Err("unexpected Darashia route".into());
    };
    assert_eq!(target, body);
    let [ring] = claim.gives.as_slice() else {
        return Err("expected one reward".into());
    };
    // Crystal 201189f8 data-global/startup/tables/door_level.lua:99-102, west door.
    let inside = cell(doc.start.x, doc.start.y, doc.start.floor);
    let gate = cell(inside.x, inside.y + 1, inside.floor);
    let outside = cell(gate.x, gate.y + 1, gate.floor);
    let route = Route {
        name: NAME,
        quest: &doc.quest,
        claim: "oteryn:reward-claim.quest.u8_5.darashia_dragon",
        reward: (&ring.item, ring.quantity),
        bounds: [
            cell(body.x, inside.y, body.floor),
            cell(outside.x, body.y, outside.floor),
        ],
        start: outside,
        ground_loot: &[],
        level: None,
        tools: &[],
    };
    run_journey(route, async move |j| {
        j.owner.admit_premium(id(40), j.admitted.game_session_id);
        level(&j.owner, &mut j.admitted, minimum - 1).await?;
        j.use_at(gate, 1, UseDisposition::Locked).await?;
        j.assert_at(outside).await?;
        j.checkpoint(false).await?;

        level(&j.owner, &mut j.admitted, minimum).await?;
        j.use_at(gate, 1, UseDisposition::Committed).await?;
        j.assert_at(gate).await?;
        j.walk(&[StepDirection::North]).await?;
        j.assert_at(inside).await?;
        j.checkpoint(false).await?;

        // Continue on the same admission. The runner checks every STEP, mint and replay,
        // including a second USE after login.
        exercise(&mut j.owner, &mut j.admitted, j.h, doc).await?;
        j.checkpoint(true).await
    })
}
