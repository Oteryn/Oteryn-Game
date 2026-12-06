use super::TestResult;

// The existing verifier host-clock hook, the fake Platform's timestamps, and
// the commit query all use one fixed instant in this disposable test database.
pub(super) struct FrozenAdmissionClock(Option<i64>);

impl FrozenAdmissionClock {
    pub(super) async fn install(h: &super::fixture::Harness, now: i64) -> TestResult<Self> {
        sqlx::query("CREATE SCHEMA preadm_clock")
            .execute(&h.pool)
            .await?;
        sqlx::query("CREATE TABLE preadm_clock.instant(singleton BOOLEAN PRIMARY KEY CHECK(singleton), value BIGINT NOT NULL)").execute(&h.pool).await?;
        sqlx::query("INSERT INTO preadm_clock.instant VALUES(true,$1)")
            .bind(now)
            .execute(&h.pool)
            .await?;
        sqlx::query("CREATE FUNCTION preadm_clock.clock_timestamp() RETURNS timestamptz LANGUAGE sql STABLE AS 'SELECT pg_catalog.to_timestamp(value::double precision) FROM preadm_clock.instant WHERE singleton'").execute(&h.pool).await?;
        sqlx::query("CREATE FUNCTION preadm_clock.statement_timestamp() RETURNS timestamptz LANGUAGE sql STABLE AS 'SELECT pg_catalog.to_timestamp(value::double precision) FROM preadm_clock.instant WHERE singleton'").execute(&h.pool).await?;
        sqlx::query("GRANT USAGE ON SCHEMA preadm_clock TO oteryn_game_runtime")
            .execute(&h.pool)
            .await?;
        sqlx::query("GRANT SELECT ON preadm_clock.instant TO oteryn_game_runtime")
            .execute(&h.pool)
            .await?;
        let mut connection = crate::gameplay_transport::fixture_checkout(h.root.checkout_ready())?;
        sqlx::query("SET search_path=preadm_clock,pg_catalog,public")
            .execute(&mut *connection)
            .await?;
        let returned = connection
            .return_to_pool_observed_until(
                std::time::Instant::now() + std::time::Duration::from_secs(5),
            )
            .await;
        assert!(matches!(
            returned,
            sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle
        ));
        Ok(Self(super::HOST_NOW.replace(Some(now))))
    }
}

impl Drop for FrozenAdmissionClock {
    fn drop(&mut self) {
        super::HOST_NOW.set(self.0);
    }
}

// The same fixture issuer and exact profile, with its accepted 30-second TTL.
pub(super) fn race_grant(now: u64) -> TestResult<String> {
    use base64::Engine as _;
    use ed25519_dalek::Signer as _;
    let token = super::house_transfer_fixtures::RecoverySource::fresh_token(91)?;
    let mut parts = token.split('.');
    let header = parts.next().ok_or("grant header")?;
    let payload = parts.next().ok_or("grant payload")?;
    let codec = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let mut claims: serde_json::Value = serde_json::from_slice(&codec.decode(payload)?)?;
    claims["iat"] = now.into();
    claims["nbf"] = now.into();
    claims["exp"] = (now + 30).into();
    let input = format!("{header}.{}", codec.encode(serde_json::to_vec(&claims)?));
    let signature = ed25519_dalek::SigningKey::from_bytes(&[31; 32]).sign(input.as_bytes());
    Ok(format!("{input}.{}", codec.encode(signature.to_bytes())))
}
