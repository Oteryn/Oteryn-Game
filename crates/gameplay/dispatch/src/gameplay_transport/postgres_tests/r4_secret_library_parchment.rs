//! Death projection, ground ownership, range and replay on the same physical body.
use super::{
    TestResult, quest_collect_owed_fixtures::move_item,
    the_way_of_the_monk_journey_fixtures as journey,
};
use crate::gameplay_transport::item_move::{LoopMoveResult, LoopTarget};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
#[test]
fn dark_knowledge_ground_pickup_once_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    journey::run(
        "dark_knowledge_ground_pickup_once_postgres",
        "oteryn:quest.the_secret_library_quest",
        vec![(32751, 32683)],
        async move |j| {
            let entry = j.position().await?;
            let at = Position {
                x: 32751,
                y: 32683,
                floor: -10,
            };
            j.seat(at).await?;
            super::questpc7_native_deaths_fixtures::prepare_native_hunter(&j.owner, &j.admitted)
                .await?;
            super::questpc7_goblin_fixtures::stalker_death(
                &mut j.owner,
                &mut j.admitted,
                "oteryn:creature.dark_knowledge",
                at,
                6500,
            )
            .await?;
            let item = "oteryn:item.tibia.i28488";
            let bodies:Vec<Vec<u8>>=sqlx::query_scalar("SELECT uuid_send(item_instance_id) FROM game_item_instances WHERE definition_production_key=$1 AND game_item_plain_corpse_source(item_instance_id)").bind(item).fetch_all(&j.h.pool).await?;
            assert_eq!(bodies.len(), 1);
            let body = bodies[0].clone().try_into().map_err(|_| "body UUID")?;
            let actor = j.admitted.runtime_actor.ok_or("participant")?;
            let fence = j.admitted.item_fence.ok_or("fence")?;
            j.seat(Position { y: 32689, ..at }).await?;
            assert_ne!(
                move_item(&j.owner, actor, fence, 6501, body, LoopTarget::MainBackpack).await,
                LoopMoveResult::Committed
            );
            j.seat(at).await?;
            assert_eq!(
                move_item(&j.owner, actor, fence, 6502, body, LoopTarget::MainBackpack).await,
                LoopMoveResult::Committed
            );
            // The Dark Knowledge room prohibits logout. Return to the pinned world entry.
            j.seat(entry).await?;
            j.reconnect().await?;
            assert_eq!(j.position().await?, entry);
            assert_eq!(
                j.inventory()
                    .await?
                    .iter()
                    .filter(|(key, _)| key == item)
                    .map(|(_, n)| *n)
                    .sum::<i64>(),
                1
            );
            Ok(())
        },
    )
}
