use super::{
    TestResult,
    qengine_voucher_stories_fixtures::quantity,
    source_map_walk_fixtures::{Place, tile, walk_premium},
};
use oteryn_protocol_oteryn::world_object::UseDisposition::Committed;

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
