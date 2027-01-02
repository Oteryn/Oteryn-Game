//! The fragrance of the Lament of the Asuras, from the use of the carried item to the stored
//! second. The row belongs to the content of the Secret Library.
use super::TestResult;
use super::fixture::{debug, id};
use super::source_map_walk_fixtures::{Place, Walk, tile, walk};
use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
use crate::gameplay_transport::item_view::ItemKey;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::reward_callbacks;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};
use std::num::NonZeroU64;

const FRAGRANCE: &str = "oteryn:item.tibia.i28495";
const STARTED: &str = "oteryn:quest-progress/quest/u11_80/the_secret_library/asuras/fragrance";

// Crystal the_lament_asuras/actions_fragrance.lua:3-12.
#[test]
fn a_fragrance_starts_the_clock_again_and_a_repeated_command_spends_nothing() -> TestResult {
    const HERE: TilePos = tile(33201, 31765, -1);
    walk(
        "library-fragrance",
        Place {
            from: tile(33196, 31760, -1),
            to: tile(33206, 31770, -1),
            start: HERE,
        },
        |walk| Box::pin(smell(walk, HERE)),
    )
}

async fn smell(walk: &mut Walk<'_, '_, '_, '_>, here: TilePos) -> TestResult {
    let row = {
        let catalogue = walk.owner.quest_catalogue.as_deref().ok_or("quests")?;
        reward_callbacks::resolved_callbacks(catalogue)?
            .iter()
            .find(|row| row.carried_item.as_deref() == Some(FRAGRANCE))
            .cloned()
            .ok_or("the content has no row for the fragrance")?
    };
    walk.give(FRAGRANCE, here).await?;
    walk.give(FRAGRANCE, here).await?;
    let [first, second] = carried(walk).await?[..] else {
        return Err("two fragrances".into());
    };

    drop(walk.lines());
    let before = now(walk).await?;
    assert_eq!(
        smell_one(walk, 6301, first).await?,
        UseDisposition::Committed
    );
    assert_eq!(walk.lines(), ["Hmmmm, what an infatuating fragrance!"]);
    let started = walk.track(STARTED).await?.ok_or("start")?;
    assert!((before..=now(walk).await?).contains(&started), "{started}");

    // The answer was lost: the same command finds its receipt.
    assert_eq!(
        smell_one(walk, 6301, first).await?,
        UseDisposition::Committed
    );
    assert_eq!(carried(walk).await?, [second]);
    assert_eq!(walk.track(STARTED).await?, Some(started));

    while now(walk).await? <= started {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    walk.pass(2)?;
    assert_eq!(
        smell_one(walk, 6302, second).await?,
        UseDisposition::Committed,
        "the first one still lasts"
    );
    assert!(walk.track(STARTED).await?.is_some_and(|at| at > started));
    assert!(carried(walk).await?.is_empty());
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts
          WHERE character_id=encode($1,'hex')::uuid AND transition_key=$2",
    )
    .bind(id(41).as_slice())
    .bind(&row.key)
    .fetch_one(&walk.h.pool)
    .await?;
    assert_eq!(receipts, 2);
    Ok(())
}

async fn now(walk: &Walk<'_, '_, '_, '_>) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&walk.h.pool)
            .await?,
    )
}

async fn carried(walk: &Walk<'_, '_, '_, '_>) -> TestResult<Vec<[u8; 16]>> {
    let fence = walk
        .owner
        .current_quest_fence(walk.admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let inventory = walk
        .owner
        .root
        .read_item_use_inventory(walk.owner.character, walk.owner.holder, fence.item_fence())
        .await
        .map_err(debug)?;
    Ok(inventory
        .backpack
        .iter()
        .flat_map(|bag| &bag.entries)
        .filter(|entry| entry.item.definition.production_key == FRAGRANCE)
        .map(|entry| entry.item.item_instance_id)
        .collect())
}

async fn smell_one(
    walk: &Walk<'_, '_, '_, '_>,
    command_id: u64,
    item: [u8; 16],
) -> TestResult<UseDisposition> {
    let session = walk.admitted.game_session_id;
    let fence = walk
        .owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let used = walk
        .owner
        .use_event_item(
            walk.admitted.runtime_actor.ok_or("actor")?,
            UseCommand {
                game_session_id: session,
                command_id,
                item_fence: Some(fence.item_fence()),
            },
            UseIntent {
                target: UseTarget::Item(NonZeroU64::MIN),
                use_with: None,
                use_with_map_item: None,
                use_with_position: None,
            },
            Some(ItemKey::Instance(item)),
            false,
        )
        .await
        .map_err(|_| "USE result")?
        .ok_or("carried callback")?;
    Ok(used.disposition)
}
