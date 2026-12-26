use super::read_executors::{OTHER_WORLD, WORLD, fixture};
use super::*;
use serde_json::Value;

const PARAMS: &str = include_str!(
    "../../../../../../docs/contracts/admin-control/v1/fixtures/adm-g14/player_deaths_daily.params.json"
);

#[tokio::test]
async fn population_queries_are_disabled_by_default() -> Result<(), WireError> {
    let mut agent = crate::tests::channel::agent()?;
    super::adm_g14::configure(&mut agent.config, &mut agent.policy);
    for id in [LEVEL_DISTRIBUTION, CHARACTERS_CREATED, PLAYER_DEATHS] {
        let mut params: Value = serde_json::from_str(PARAMS)?;
        params["query_id"] = json!(id);
        let request = super::adm_g14::analytics_request(params)?;
        let response = agent.process(&request).await.map_err(code)?;
        assert_eq!(
            response.error.map(|detail| detail.code),
            Some(ErrorCode::AdmUnknownOperation),
            "{id}"
        );
    }
    Ok(())
}

#[test]
fn postgres_population_counts_are_withheld_below_five_accounts() -> Result<(), WireError> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_on_thread(population)
}

async fn population(pool: &sqlx::PgPool) -> Result<(), WireError> {
    crate::read::database::MIGRATOR.run(pool).await?;
    fixture(pool).await?;
    // Six accounts own one character each: five of level 30, one of level 900. The character of the
    // fixture has no progression record. On the last released day five characters of the World were
    // created, five died to a dragon and four to a blow without a classification. One more creation
    // is in the other World, and one more death is of yesterday.
    pool.execute(sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        r"
        BEGIN;
        SET LOCAL session_replication_role=replica;
        CREATE TEMP TABLE person ON COMMIT DROP AS
            SELECT n, game_character_uuid_v7() AS account_id, game_character_uuid_v7() AS character_id,
                   floor(extract(epoch FROM now()) / 86400)::bigint * 86400000 AS today
              FROM generate_series(1, 6) n;
        INSERT INTO game_character_account_guards SELECT account_id FROM person;
        INSERT INTO game_character_roots(
            character_id,account_id,world_id,lifecycle,character_revision,profile_revision,
            ruleset_revision,content_revision,starter_template_revision,name)
        SELECT character_id,account_id,'{WORLD}',1,1,'p','r','c','s','Reader' || chr(96 + n) FROM person;
        INSERT INTO game_character_progression_state(
            character_id,character_revision,level,total_experience,profile_revision,ruleset_revision,
            content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,
            reward_revision)
        SELECT character_id,1,CASE WHEN n = 6 THEN 900 ELSE 30 END,0,'p','r','c','s','e','d','q','w' FROM person;
        INSERT INTO game_character_operation_receipts(
            operation_id,command_binding,account_id,character_id,world_id,character_revision,event_id,
            occurred_at,server_build_id,transaction_id,issuer_decision_id,intent_source_revision,
            issued_at_source,expires_at_source)
        SELECT game_character_uuid_v7(),'\x01',account_id,character_id,
               CASE WHEN n = 6 THEN '{OTHER_WORLD}'::uuid ELSE '{WORLD}'::uuid END,1,
               game_character_uuid_v7(),today - 2 * 86400000 + n,'test',game_character_uuid_v7(),
               gen_random_uuid(),n,1,2
          FROM person;
        CREATE TEMP TABLE death ON COMMIT DROP AS
            SELECT game_character_uuid_v7() AS occurrence_id, character_id, kind,
                   today - (CASE WHEN kind = 3 THEN 1 ELSE 2 END) * 86400000 + 1 AS at_ms
              FROM person CROSS JOIN generate_series(1, 3) kind
             WHERE n <= CASE kind WHEN 1 THEN 5 WHEN 2 THEN 4 ELSE 1 END;
        INSERT INTO game_character_death_receipts(
            death_occurrence_id,command_binding,policy_digest,character_id,original_character_revision,
            committed_character_revision,level_before,level_after,experience_before,experience_after,
            experience_lost,blessings_before,blessings_after,amulet_of_loss_item_id,lost_item_ids,
            death_world_id,death_channel_id,death_spatial_position,death_map_revision,respawn_position,
            death_policy_revision,profile_revision,ruleset_revision,content_revision,simulation_revision,
            evidence_revision,declaration_revision,policy_revision,reward_revision,committed_at)
        SELECT occurrence_id,'\x01',decode(repeat('01',32),'hex'),character_id,kind,kind + 1,30,30,0,0,0,
               '{{}}','{{}}',NULL,'{{}}','{WORLD}',game_character_uuid_v7(),'\x01','m','\x01',
               'd','p','r','c','s','e','d','q','w',at_ms
          FROM death;
        INSERT INTO game_public_death_classifications(death_occurrence_id,pvp,publishable,killer_key)
        SELECT occurrence_id,false,true,'oteryn:creature.dragon' FROM death WHERE kind = 1;
        COMMIT;
    "
    ))))
    .await?;

    let read_pool = PgPoolOptions::new()
        .after_connect(|conn, _| {
            Box::pin(async move {
                sqlx::query("SET ROLE oteryn_game_admin_read")
                    .execute(conn)
                    .await?;
                Ok(())
            })
        })
        .connect_with(pool.connect_options().as_ref().clone())
        .await?;
    let (from, released, to): (String, String, String) = sqlx::query_as(
        "SELECT to_char(day - interval '3 days', 'YYYY-MM-DD') || 'T00:00:00Z',
                to_char(day - interval '2 days', 'YYYY-MM-DD') || 'T00:00:00Z',
                to_char(day + interval '1 day', 'YYYY-MM-DD') || 'T00:00:00Z'
           FROM (SELECT date_trunc('day', now() AT TIME ZONE 'UTC') AS day) today",
    )
    .fetch_one(pool)
    .await?;
    let base = crate::tests::channel::agent()?;
    let mut agent = crate::channel::Agent::new(
        base.config,
        base.policy,
        base.transport,
        Some(read_pool),
        PostgresStore { pool: pool.clone() },
        base.clock,
        base.signing_key,
    );
    super::adm_g14::configure(&mut agent.config, &mut agent.policy);
    agent.config.analytics_population_enabled = true;
    agent.config.analytics_worlds.insert(
        WORLD.into(),
        crate::config::AnalyticsContext {
            launched_at: "2020-01-01T00:00:00Z".into(),
            ruleset_revision: "test-rules".into(),
            content_revision: "test-content".into(),
        },
    );
    let ask = |id: &str, to: &str| -> Result<Request, WireError> {
        let mut params: Value = serde_json::from_str(PARAMS)?;
        params["query_id"] = json!(id);
        params["from"] = json!(from);
        params["to"] = json!(to);
        super::adm_g14::analytics_request(params)
    };

    let levels = agent
        .process(&ask(LEVEL_DISTRIBUTION, &to)?)
        .await
        .map_err(code)?;
    let levels = serde_json::to_value(levels)?;
    let cells: Vec<(Value, Value)> = levels["result"]["rows"]
        .as_array()
        .ok_or("no rows")?
        .iter()
        .map(|row| (row["key"].clone(), row["value"].clone()))
        .collect();
    // One account is withheld as null. An empty band is a true zero.
    let expected = [
        ("1_7", json!("0")),
        ("8_19", json!("0")),
        ("20_49", json!("5")),
        ("50_99", json!("0")),
        ("100_199", json!("0")),
        ("200_499", json!("0")),
        ("500_999", json!(null)),
        ("1000_plus", json!("0")),
        ("unknown", json!(null)),
    ]
    .map(|(key, value)| (json!(key), value));
    assert_eq!(cells, expected);
    assert!(levels["result"]["watermark"].is_string());
    // A snapshot cannot answer for days that are over.
    let past = agent
        .process(&ask(LEVEL_DISTRIBUTION, &released)?)
        .await
        .map_err(code)?;
    assert_eq!(
        past.error.map(|detail| detail.code),
        Some(ErrorCode::AdmInvalidParams)
    );

    let created = agent
        .process(&ask(CHARACTERS_CREATED, &to)?)
        .await
        .map_err(code)?;
    let created = serde_json::to_value(created)?;
    assert_eq!(
        created["result"]["rows"],
        json!([{"bucket_start": released, "key": "all", "value": "5"}])
    );
    assert_eq!(created["result"]["watermark"], json!(null));

    let deaths = agent
        .process(&ask(PLAYER_DEATHS, &to)?)
        .await
        .map_err(code)?;
    let deaths = serde_json::to_value(deaths)?;
    assert_eq!(
        deaths["result"]["rows"],
        json!([
            {"bucket_start": released, "key": "oteryn:creature.dragon", "value": "5"},
            {"bucket_start": released, "key": "unknown", "value": null},
        ])
    );
    Ok(())
}
