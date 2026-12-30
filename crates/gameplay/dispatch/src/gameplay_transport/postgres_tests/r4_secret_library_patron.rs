use super::{
    TestResult,
    m39_bone_journey_fixtures::{carried, stage},
    the_way_of_the_monk_journey_fixtures as journey,
};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
#[test]
fn gareth_patron_purchase_once_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let npc = "oteryn:npc.gareth";
    let p = super::npc_placement_fixtures::published(npc)?.ok_or("Gareth")?;
    let c = &p["cell"];
    let site = Position {
        x: serde_json::from_value(c["x"].clone())?,
        y: serde_json::from_value(c["y"].clone())?,
        floor: -serde_json::from_value::<i8>(c["floor"].clone())?,
    };
    journey::run(
        "gareth_patron_purchase_once_postgres",
        "oteryn:quest.cults_of_tibia_quest",
        vec![(site.x, site.y)],
        async move |j| {
            let [gareth] =
                super::questl2_fixture::install_at(&j.owner, &j.admitted, [npc], [site]).await?;
            j.seat(Position {
                x: site.x - 1,
                ..site
            })
            .await?;
            let words = ["hi", "patron", "yes"];
            j.talk(gareth, &words).await?;
            assert_eq!(carried(j.h, 25689).await?, 0);
            let coin = "oteryn:item.tibia.i3043";
            super::worn_gear_fixtures::seed_in_the_backpack(j.h, &[(91, coin, 21), (92, coin, 22)])
                .await?;
            for _ in 0..2 {
                j.talk(gareth, &words).await?;
                assert_eq!(carried(j.h, 25689).await?, 1);
                assert_eq!(carried(j.h, 3043).await?, 1);
                assert_eq!(
                    stage(
                        j.h,
                        "oteryn:quest-progress/quest/u11_40/cults_of_tibia/mot_a/mission"
                    )
                    .await?,
                    Some(2)
                );
                assert_eq!(stage(j.h,"oteryn:quest-progress/quest/u11_40/cults_of_tibia/mot_a/access_door_investigation").await?,Some(1));
            }
            Ok(())
        },
    )
}
