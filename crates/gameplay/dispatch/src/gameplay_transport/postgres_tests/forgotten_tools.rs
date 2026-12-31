use super::{
    TestResult,
    fixture::debug,
    qengine_voucher_stories_fixtures::quantity,
    rust_lottery_fixtures::exchange_latest_source,
    source_map_walk_fixtures::{Place, tile, walk_premium},
};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition::Committed, UseIntent, UseTarget, encode_item_use_intent,
};
use std::num::NonZeroU64;

// Crystal 201189f8 actions_bird_cage.lua:12-25. Direct USE carries no second target.
#[test]
fn occupied_cage_releases_directly_only_at_tree() -> TestResult {
    walk_premium(
        "forgotten-cage",
        Place {
            from: tile(32734, 32114, -10),
            to: tile(32740, 32120, -10),
            start: tile(32736, 32117, -10),
        },
        |w| {
            Box::pin(async move {
                let item = "oteryn:item.tibia.i23813";
                let site = tile(32737, 32117, -10);
                let track = "oteryn:quest-progress/quest/u11_02/forgotten_knowledge/bird_counter";
                w.give(item, site).await?;
                let reference = w
                    .owner
                    .active_generation
                    .and_then(|g| g.native_gameplay())
                    .and_then(|n| n.item_index())
                    .and_then(|i| i.definition_ref("Item", item, "definition-r1"))
                    .ok_or("cage")?;
                let payload = encode_item_use_intent(&UseIntent {
                    target: UseTarget::Item(NonZeroU64::MIN),
                    use_with: None,
                    use_with_map_item: None,
                    use_with_position: None,
                })
                .map_err(debug)?;
                for at_tree in [false, true] {
                    if at_tree {
                        w.stand(site).await?;
                    }
                    w.pass(2)?;
                    let cmd = w.admitted.continuity.next_command_id;
                    let (next, result, actual) = exchange_latest_source(
                        w.owner,
                        *w.admitted,
                        cmd,
                        &payload,
                        Some(reference),
                    )
                    .await?;
                    *w.admitted = next;
                    if !at_tree {
                        assert_ne!(result, Committed);
                        assert_eq!(quantity(w.h, 23813).await?, 1);
                        continue;
                    }
                    assert_eq!(result, Committed);
                    assert_eq!(w.track(track).await?, Some(1));
                    w.pass(2)?;
                    let _ = exchange_latest_source(
                        w.owner,
                        *w.admitted,
                        w.admitted.continuity.next_command_id,
                        &actual,
                        None,
                    )
                    .await?;
                    assert_eq!(quantity(w.h, 23813).await?, 0);
                    assert_eq!(quantity(w.h, 23812).await?, 1);
                    assert_eq!(w.track(track).await?, Some(1));
                }
                Ok(())
            })
        },
    )
}

#[test]
fn portrait_requires_the_old_desk_and_pays_once() -> TestResult {
    walk_premium(
        "forgotten-desk",
        Place {
            from: tile(32857, 31641, -10),
            to: tile(32863, 31647, -10),
            start: tile(32860, 31645, -10),
        },
        |w| {
            Box::pin(async move {
                let desk = tile(32860, 31644, -10);
                let picture = "oteryn:item.tibia.i23732";
                assert_eq!(w.use_object(desk, 2).await?, Committed);
                w.give(picture, desk).await?;
                assert_ne!(w.use_tool(picture, desk, 0).await?, Committed);
                assert_eq!(quantity(w.h, 23732).await?, 1);
                assert_eq!(w.use_tool(picture, desk, 2).await?, Committed);
                assert_eq!(quantity(w.h, 23732).await?, 0);
                assert_eq!(w.use_object(desk, 2).await?, Committed);
                w.give(picture, desk).await?;
                assert_ne!(w.use_tool(picture, desk, 2).await?, Committed);
                assert_eq!(quantity(w.h, 23732).await?, 1);
                assert_eq!(quantity(w.h, 23733).await?, 1);
                Ok(())
            })
        },
    )
}
