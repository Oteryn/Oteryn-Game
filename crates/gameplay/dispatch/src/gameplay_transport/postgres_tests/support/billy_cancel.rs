use super::classic_quests_fixtures::{install, talk};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult, fixture::Harness};
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let [npc] = install(owner, admitted, ["oteryn:npc.billy"]).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "quest fence")?
        .ok_or("current player")?;
    super::quest_world_callbacks_fixtures::input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: Position {
                x: 33293,
                y: 31677,
                floor: -15,
            },
            item: "oteryn:item.tibia.i3466".into(),
            count: 1,
        },
        52001,
        true,
    )
    .await?;
    let inventory = || async {
        sqlx::query_as::<_,(i64,i64)>("SELECT count(*) FILTER (WHERE definition_production_key='oteryn:item.tibia.i3466'), count(*) FILTER (WHERE definition_production_key='oteryn:item.tibia.i7876') FROM game_item_instances WHERE lifecycle=1").fetch_one(&h.pool).await
    };
    talk(owner, admitted, npc, 41, "hi").await?;
    for (id, word) in [(42, "maybe later"), (45, "no")] {
        assert_eq!(
            talk(owner, admitted, npc, id, "pan").await?,
            ["Have you found a pan for me?"]
        );
        assert_eq!(
            talk(owner, admitted, npc, id + 1, word).await?,
            ["Then go and look for one!"]
        );
        // A stale yes must not buy anything after cancellation.
        let lines = talk(owner, admitted, npc, id + 2, "yes").await?;
        assert!(!lines.iter().any(|text| text.contains("A pan!")));
        assert_eq!(inventory().await?, (1, 0));
    }
    talk(owner, admitted, npc, 48, "pan").await?;
    talk(owner, admitted, npc, 49, "yes").await?;
    assert_eq!(inventory().await?, (0, 1));
    Ok(())
}
