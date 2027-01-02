use super::{
    TestResult, fixture::id, m39_bone_journey_fixtures::carried,
    quest_world_callbacks_fixtures::callback, rottin_bushwhacking_fixtures::use_quest_tool,
    the_way_of_the_monk_journey_fixtures as journey,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition::{Committed, Rejected};

#[test]
fn falcon_chalk_and_ordered_vessels_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    journey::run(
        "falcon_chalk_and_ordered_vessels_postgres",
        "oteryn:quest.the_secret_library_quest",
        vec![(33201, 31764), (33356, 31309)],
        async move |j| {
            let page = callback("secret-library/mystic-page")?
                .selector
                .native
                .ok_or("page")?;
            j.seat(Position {
                x: page.position.x + 1,
                ..page.position
            })
            .await?;
            for result in [Committed, Rejected] {
                j.use_at(page.position, page.ordinal, result).await?;
            }
            assert_eq!(carried(j.h, 28461).await?, 1);
            let bucket = "oteryn:item.tibia.i2873";
            super::worn_gear_fixtures::seed_in_the_backpack(
                j.h,
                &[(91, bucket, 21), (92, bucket, 22), (93, bucket, 23)],
            )
            .await?;
            let mut tx = j.h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            for (source, fluid) in [(92, 5i16), (93, 1)] {
                sqlx::query("INSERT INTO game_item_fluid_states SELECT item_instance_id,world_id,$2,minted_transaction_id FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(source).as_slice()).bind(fluid).execute(&mut *tx).await?;
            }
            tx.commit().await?;
            for (i, (key, source, expected)) in [
                ("chalk-33199-31761", 91, Committed),
                ("symbol", 93, Rejected),
                ("symbol", 92, Committed),
                ("symbol", 93, Committed),
                ("symbol", 93, Rejected),
            ]
            .into_iter()
            .enumerate()
            {
                let target = callback(&format!("secret-library/{key}"))?
                    .selector
                    .native
                    .ok_or("target")?;
                let Position { x, y, floor } = target.position;
                j.seat(Position { x: x + 1, y, floor }).await?;
                assert_eq!(
                    use_quest_tool(
                        &mut j.owner,
                        j.admitted,
                        TilePos { x, y, floor },
                        target.ordinal,
                        7200 + u64::try_from(i)?,
                        source
                    )
                    .await?,
                    expected
                );
            }
            assert_eq!(carried(j.h, 28468).await?, 1);
            assert_eq!(
                sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_fluid_transitions")
                    .fetch_one(&j.h.pool)
                    .await?,
                2
            );
            Ok(())
        },
    )
}
