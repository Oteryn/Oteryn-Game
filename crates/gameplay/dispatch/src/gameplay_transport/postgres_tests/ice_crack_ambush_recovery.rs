//! The chakoyas under an ice crack come once, also when the answer of the use was lost.
use super::TestResult;
use super::source_map_walk_fixtures::{Place, Walk, tile, walk};
use crate::gameplay_transport::connection::FreshAdmissionAuthority as _;
use crate::map::overlay::TilePos;

const PICK: &str = "oteryn:item.tibia.i3456";
const CRACK: TilePos = tile(32399, 31051, -7);
const HERE: TilePos = tile(32398, 31050, -7);
const ISLANDS: &str = "oteryn:quest-progress/quest/u8_0/the_ice_islands";

// Crystal register_actions.lua:721-752.
#[test]
fn a_lost_answer_still_brings_the_chakoyas_once() -> TestResult {
    walk(
        "ice-crack-ambush-recovery",
        Place {
            from: tile(32395, 31046, -7),
            to: tile(32400, 31052, -7),
            start: HERE,
        },
        |walk| Box::pin(lose_answer(walk)),
    )
}

async fn lose_answer(walk: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let mission = format!("{ISLANDS}/mission02");
    walk.remember(&[
        (format!("{ISLANDS}/questline").as_str(), 3),
        (mission.as_str(), 1),
    ])
    .await?;
    walk.give(PICK, HERE).await?;
    assert_eq!(creatures(walk).await, 0);
    walk.owner
        .states
        .quest_callbacks
        .interrupt_after_commit
        .store(true, std::sync::atomic::Ordering::Release);
    assert!(
        walk.use_tool(PICK, CRACK, 1).await.is_err(),
        "the answer of the committed use is lost"
    );
    let session = walk.admitted.game_session_id;
    assert_eq!(walk.track(&mission).await?, Some(2));
    assert_eq!(creatures(walk).await, 0);
    assert!(walk.owner.has_pending_quest_callback(session));

    assert!(walk.owner.reconcile_quest_callbacks(session).await);
    assert!(!walk.owner.has_pending_quest_callback(session));
    assert_eq!(creatures(walk).await, 2);
    assert_eq!(walk.track(&mission).await?, Some(2));

    assert!(walk.owner.reconcile_quest_callbacks(session).await);
    assert_eq!(creatures(walk).await, 2, "nothing is left to bring again");
    Ok(())
}

async fn creatures(walk: &Walk<'_, '_, '_, '_>) -> usize {
    walk.owner
        .runtime
        .lock()
        .await
        .visible_entities()
        .creatures
        .len()
}
