use crate::bestiary_postgres_harness::{Harness, TestResult, configured_admin, debug, runtime};

const BEFORE: &str = include_str!("../../../migrations/2460_quest_carried_recipes.sql");
const AFTER: &str = include_str!("../../../migrations/5307_quest_recipe_without_reward.sql");
const TABLES: &str = "CREATE SCHEMA recipe_without_reward;
SET search_path=recipe_without_reward,pg_catalog;
CREATE TABLE game_quest_reward_sources (
 character_id UUID,cause_id UUID,cause_ordinal NUMERIC,transition_key TEXT,plan JSONB,
 created_xact_id xid8 NOT NULL DEFAULT pg_current_xact_id());
CREATE TABLE game_quest_callback_consumptions (
 character_id UUID,cause_id UUID,cause_ordinal NUMERIC,transition_key TEXT,
 item_instance_id UUID,before_item JSONB,quantity INTEGER,replacement TEXT,location_kind TEXT,
 proof BYTEA,created_xact_id xid8 NOT NULL DEFAULT pg_current_xact_id());";
/// $1 is the plan and $2 the number of consumed operands.
const CONSUME: &str = "INSERT INTO game_quest_callback_consumptions(character_id,cause_id,
 cause_ordinal,transition_key,item_instance_id,before_item,quantity,location_kind,proof)
 SELECT uuid_nil,uuid_nil,1,'recipe',ids[n],
  jsonb_build_object('definition_production_key',
   CASE n WHEN 1 THEN $1::jsonb->>'recipe_source' ELSE $1::jsonb->>'carried_target' END),
  1,'container',convert_to(jsonb_build_object('reward_callback',$1::jsonb,'carried_use',
   jsonb_build_object('intent','[1]'::jsonb,
    'source',(SELECT jsonb_agg(get_byte(uuid_send(ids[1]),i) ORDER BY i) FROM generate_series(0,15) i),
    'recipe_target',(SELECT jsonb_agg(get_byte(uuid_send(ids[2]),i) ORDER BY i) FROM generate_series(0,15) i)
   ))::text,'UTF8')
 FROM (SELECT '00000000-0000-0000-0000-000000000000'::uuid AS uuid_nil,
   ARRAY['00000000-0000-7000-8000-000000000001','00000000-0000-7000-8000-000000000002']::uuid[] AS ids) k,
  generate_series(1,$2::integer) n";

fn plan(give: serde_json::Value, storage: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "recipe_source": "oteryn:item.test.ointment", "carried_target": "oteryn:item.test.scream",
        "take": [{"item": "oteryn:item.test.ointment", "count": 1},
                 {"item": "oteryn:item.test.scream", "count": 1}],
        "give": give, "storage": storage
    })
}

/// Whether the guard admits this plan with this many consumed operands.
async fn admits(
    connection: &mut sqlx::PgConnection,
    plan: &serde_json::Value,
    operands: i32,
) -> TestResult<bool> {
    sqlx::raw_sql("BEGIN; SET CONSTRAINTS ALL DEFERRED")
        .execute(&mut *connection)
        .await?;
    let text = plan.to_string();
    sqlx::query(CONSUME)
        .bind(&text)
        .bind(operands)
        .execute(&mut *connection)
        .await?;
    sqlx::query(
        "INSERT INTO game_quest_reward_sources(character_id,cause_id,cause_ordinal,transition_key,plan)
         VALUES('00000000-0000-0000-0000-000000000000','00000000-0000-0000-0000-000000000000',1,'recipe',$1::jsonb)",
    )
    .bind(&text)
    .execute(&mut *connection)
    .await?;
    let checked = sqlx::raw_sql("SET CONSTRAINTS game_quest_recipe_use_consistent IMMEDIATE")
        .execute(&mut *connection)
        .await;
    sqlx::raw_sql("ROLLBACK").execute(&mut *connection).await?;
    match checked {
        Ok(_) => Ok(true),
        Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("23514") => Ok(false),
        Err(error) => Err(error.into()),
    }
}

async fn exercise(connection: &mut sqlx::PgConnection) -> TestResult {
    let progress = serde_json::json!([{"track": "t", "minimum": 2, "maximum": 2, "set": 3}]);
    let kept =
        serde_json::json!([{"track": "t", "minimum": 2, "maximum": 2, "set": 2, "preserve": true}]);
    let item = serde_json::json!({"item": "oteryn:item.test.mix", "count": 1, "contents": []});
    let broken = plan(serde_json::Value::Null, progress.clone());
    sqlx::raw_sql(TABLES).execute(&mut *connection).await?;
    sqlx::raw_sql(BEFORE).execute(&mut *connection).await?;
    assert!(
        !admits(connection, &broken, 2).await?,
        "the guard of 2460 asks for an item"
    );
    // A second run finds its own text and changes nothing.
    for _ in 0..2 {
        sqlx::raw_sql(AFTER).execute(&mut *connection).await?;
    }
    assert!(admits(connection, &broken, 2).await?);
    assert!(admits(connection, &plan(item, progress), 2).await?);
    assert!(
        !admits(connection, &broken, 1).await?,
        "both operands are gone"
    );
    for storage in [serde_json::json!([]), kept, serde_json::Value::Null] {
        assert!(!admits(connection, &plan(serde_json::Value::Null, storage), 2).await?);
    }
    Ok(())
}

#[test]
fn a_recipe_without_a_reward_must_move_a_track_and_take_both_items() -> TestResult {
    let Some(admin) = configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            runtime().map_err(debug)?.block_on(async {
                let harness =
                    Harness::create_with_admission_seed(admin, "recipe_no_reward", false, false)
                        .await
                        .map_err(debug)?;
                let result = async {
                    let mut connection = harness.pool.acquire().await?;
                    exercise(&mut connection).await?;
                    // The pool must not hand on this search path.
                    connection.close().await?;
                    Ok::<_, Box<dyn std::error::Error>>(())
                }
                .await
                .map_err(debug);
                harness.cleanup().await.map_err(debug)?;
                result?;
                eprintln!("RECIPE_WITHOUT_REWARD PG EXECUTED");
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "recipe PostgreSQL worker failed")??;
    Ok(())
}
