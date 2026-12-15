use super::read_executors::{ACCOUNT, CHARACTER, OTHER_WORLD, WORLD, fixture};
use super::*;

const GUILD: &str = "019a5620-0000-7000-8000-0000000000a1";
const HOUSE: &str = "oteryn:content.house.adm_g12_plan";

#[test]
fn postgres_adm_g12_planning_queries_use_current_world_scoped_native_data() -> Result<(), WireError>
{
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_on_thread(planning_cases)
}

async fn planning_cases(pool: &sqlx::PgPool) -> Result<(), WireError> {
    crate::read::database::MIGRATOR.run(pool).await?;
    fixture(pool).await?;
    let mut tx = pool.begin().await?;
    tx.execute("SET LOCAL session_replication_role=replica")
        .await?;
    sqlx::query("INSERT INTO game_guilds(guild_id,world_id,name,state,formation_deadline,revision,created_at)
        VALUES($1::text::uuid,$2::text::uuid,'Planning Guild',1,9999999999999,1,1)")
        .bind(GUILD).bind(WORLD).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_guild_ranks VALUES($1::text::uuid,1,'Leader')")
        .bind(GUILD)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_guild_members VALUES($1::text::uuid,$2::text::uuid,1,'',1)")
        .bind(CHARACTER)
        .bind(GUILD)
        .execute(&mut *tx)
        .await?;
    sqlx::query("WITH p AS (INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest,
           owner_character_id,owner_account_id,acquisition_receipt_ref,paid_until)
        VALUES($1::text::uuid,$2,'private_house',3,0,sha256('read fixture'::bytea),$3::text::uuid,$4::text::uuid,
            uuidv7(),clock_timestamp()+interval '1 day') RETURNING *)
        INSERT INTO game_house_ownership(world_id,house_key,owner_character_id,ownership_revision,acquisition_receipt_ref)
        SELECT world_id,house_key,owner_character_id,ownership_generation,acquisition_receipt_ref FROM p")
        .bind(WORLD).bind(HOUSE).bind(CHARACTER).bind(ACCOUNT).execute(&mut *tx).await?;
    tx.commit().await?;

    let mut agent = crate::tests::channel::agent()?;
    let result_key = ed25519_dalek::SigningKey::from_bytes(&[8; 32]);
    agent.signing_key = result_key.clone();
    agent.config.worlds = vec![WORLD.into(), OTHER_WORLD.into()];
    agent.config.environment_trust = Some(crate::config::EnvironmentTrust {
        environment: crate::policy::Environment::Staging,
        public_key: result_key.verifying_key(),
        not_before: NOW - 1,
        not_after: NOW + 60,
    });
    agent.policy.environment = Some(crate::policy::Environment::Staging);
    agent.read_pool = Some(pool.clone());
    for (index, (operation, parameters, fixture)) in [
        (Operation::GuildGet, json!({"guild_id":GUILD}), include_bytes!("../../../../../../docs/contracts/admin-control/v1/fixtures/adm-g12/guild.get.request.json").as_slice()),
        (Operation::HouseGet, json!({"house_key":HOUSE}), include_bytes!("../../../../../../docs/contracts/admin-control/v1/fixtures/adm-g12/house.get.request.json").as_slice()),
    ].into_iter().enumerate() {
        agent.policy.operations.insert(operation.name().into(), crate::policy::OperationPolicy {
            min_risk_class: operation.minimum(),
            allowed_permissions: [operation.permission().into()].into(),
            worlds: [WORLD.into()].into(),
        });
        let mut request: Request = serde_json::from_value(parse_json(fixture)?["request"].clone())?;
        request.request_id = uuid::Uuid::now_v7().to_string();
        request.admin_operation_id = request.request_id.clone();
        request.nonce = URL_SAFE_NO_PAD.encode([40+u8::try_from(index)?;16]);
        request.target.world_id = Some(WORLD.into());
        request.params = parameters;
        resign(&mut request)?;
        let response = agent.process(&request).await.map_err(code)?;
        assert_eq!(response.status,Status::Succeeded, "{operation:?}: {:?}", response.error.map(|error| error.code));
        let result = serde_json::to_value(response.result.ok_or("missing planning result")?)?;
        operation.validate_result(&result)?;
        match operation {
            Operation::GuildGet => assert_eq!(result["members"],1),
            Operation::HouseGet => assert_eq!(result["drain_batches"],1),
            _ => return Err("unexpected planning query".into()),
        }
        request.request_id = uuid::Uuid::now_v7().to_string();
        request.admin_operation_id = request.request_id.clone();
        request.nonce = URL_SAFE_NO_PAD.encode([60+u8::try_from(index)?;16]);
        request.target.world_id = Some(OTHER_WORLD.into());
        resign(&mut request)?;
        let response = agent.process(&request).await.map_err(code)?;
        assert_eq!(response.error.map(|error| error.code),Some(ErrorCode::AdmForbidden));
    }
    Ok(())
}
