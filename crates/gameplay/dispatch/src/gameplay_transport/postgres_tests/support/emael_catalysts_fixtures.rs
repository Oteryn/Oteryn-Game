use super::fixture::Harness;
use super::token_exchanges_fixtures::mint;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

async fn backpack_item(h: &Harness, item: u32) -> TestResult<[u8; 16]> {
    let id: sqlx::types::Uuid = sqlx::query_scalar(
        "SELECT i.item_instance_id FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key=$1 ORDER BY i.item_instance_id LIMIT 1",
    )
    .bind(format!("oteryn:item.tibia.i{item}"))
    .fetch_one(&h.pool)
    .await?;
    Ok(*id.as_bytes())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::qengine_rewards_fixtures::talk;
    use super::questpc7_outfit_items_fixtures::quantity;

    super::qd_world_fixtures::select_talk_capabilities(owner, admitted, &[3, 6, 25])?;
    let [emael] =
        super::classic_quests_fixtures::install(owner, admitted, ["oteryn:npc.emael"]).await?;
    mint(owner, admitted, 2854, 1, 919_999).await?;
    let bag = backpack_item(h, 2854).await?;
    let mut granted = 0;
    for (word, input, cost, base) in [
        ("lesser", 54266, 20_u16, 920_000),
        ("proficiency", 51588, 4_u16, 930_000),
    ] {
        mint(owner, admitted, input, cost - 1, base).await?;
        for (i, text) in ["hi", "catalyst", word].into_iter().enumerate() {
            talk(owner, admitted, emael, base + 10 + u64::try_from(i)?, text).await?;
        }
        assert_eq!(
            talk(owner, admitted, emael, base + 13, "yes").await?,
            NpcIntentDisposition::Rejected
        );
        assert_eq!(quantity(h, input).await?, i64::from(cost) - 1);
        assert_eq!(quantity(h, 51589).await?, granted);

        // Put the first stack in a child bag so the second pickup cannot merge into it.
        super::qengine_rewards_fixtures::into_bag(
            owner,
            admitted,
            backpack_item(h, input).await?,
            bag,
            base + 3,
        )
        .await?;
        mint(owner, admitted, input, 1, base + 1).await?;
        let stacks: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1",
        )
        .bind(format!("oteryn:item.tibia.i{input}"))
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(stacks, 2, "exercise one payment across separate instances");
        for (i, text) in ["catalyst", word, "no", "yes", "catalyst", word]
            .into_iter()
            .enumerate()
        {
            talk(owner, admitted, emael, base + 20 + u64::try_from(i)?, text).await?;
        }
        assert_eq!(quantity(h, 51589).await?, granted);
        assert_eq!(quantity(h, input).await?, i64::from(cost));

        assert_eq!(
            talk(owner, admitted, emael, base + 30, "yes").await?,
            NpcIntentDisposition::Ok
        );
        granted += 1;
        assert_eq!(quantity(h, 51589).await?, granted);
        assert_eq!(quantity(h, input).await?, 0);
        mint(owner, admitted, input, cost, base + 2).await?;
        assert_eq!(
            talk(owner, admitted, emael, base + 30, "yes").await?,
            NpcIntentDisposition::Ok
        );
        assert_eq!(quantity(h, input).await?, i64::from(cost));
        assert_eq!(quantity(h, 51589).await?, granted);
        assert_eq!(
            talk(owner, admitted, emael, base + 31, "yes").await?,
            NpcIntentDisposition::Ok
        );
        granted += 1;
        assert_eq!(quantity(h, input).await?, 0);
        assert_eq!(quantity(h, 51589).await?, granted);
        talk(owner, admitted, emael, base + 32, "bye").await?;
    }
    eprintln!("EMAEL_CATALYSTS_PG_EXECUTED");
    Ok(())
}
