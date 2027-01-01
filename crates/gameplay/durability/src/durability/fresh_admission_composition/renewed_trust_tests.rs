//! PostgreSQL proof that a login commits with newer signing trust only when it says the
//! same. Accounts, keys and the runtime are published through their real owners; only the
//! Platform response bodies are made here.
use super::*;
use crate::bestiary_postgres_harness as fixture;
use crate::durability::native_admission_source::{
    DescriptorRegistration, FreshStoreProvenance, NativeSourceOperation, NativeSourceSubject,
    SourceObservation,
};
use crate::foundation::admission_authority_publication::FreshAdmissionClaimTransitionV1;
use crate::foundation::fnd04_verifier::{
    FreshDurabilityCurrentAuthorityV1, FreshDurabilityTrustContext,
    verify_fresh_grant_durability_v1,
};
use crate::foundation::fresh_admission_durability::{
    FreshAdmissionCommitAuthorizationV1, FreshAdmissionDurabilityFlowV1,
    FreshAdmissionDurabilityPortV1, FreshAdmissionOperationV1, FreshAdmissionSubmissionV1,
};
use crate::foundation::{AuthenticatedTransportRefV1, GameSessionId};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::{Signer, SigningKey};
use fixture::{TestResult, debug, id};
use std::sync::Arc;
use std::sync::atomic::Ordering;

mod player_pass_tests;

const SOURCE: &str = "renewed-trust-platform";
const OLD_KEY: &str = "key-old";
const NEW_KEY: &str = "key-new";

async fn clock(pool: &sqlx::PgPool) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(pool)
            .await?,
    )
}

#[derive(Clone, Copy)]
struct Trust<'a> {
    key_id: &'a str,
    revision: u64,
    observed_at: i64,
    trusted: bool,
    public_key: [u8; 32],
}

fn trust_observation(trust: Trust<'_>) -> TestResult<SourceObservation> {
    // The Platform names a decision after its revision, and the wire decoder requires it.
    let decision = trust.revision.to_string();
    let body = serde_json::json!({
        "version": 1, "operation": "ReadFreshSigningTrustV1", "result": "observed",
        "source_authority": SOURCE, "source_revision": trust.revision.to_string(),
        "decision_identity": decision, "source_observed_at": trust.observed_at.to_string(),
        "clock_uncertainty_seconds": "0", "issuer": FRESH_ISSUER,
        "profile": PRE_ADMISSION_PROFILE, "key_purpose": FRESH_KEY_PURPOSE,
        "key_id": trust.key_id, "trusted": trust.trusted,
        "public_key": URL_SAFE_NO_PAD.encode(trust.public_key),
    });
    Ok(SourceObservation {
        source_authority: SOURCE.into(),
        operation: NativeSourceOperation::ReadFreshSigningTrustV1,
        subject: NativeSourceSubject::signing_trust(
            FRESH_ISSUER,
            PRE_ADMISSION_PROFILE,
            FRESH_KEY_PURPOSE,
            trust.key_id,
        )?,
        source_revision: trust.revision,
        decision_identity: decision,
        observed_at: trust.observed_at,
        semantic_facts: serde_json::to_vec(&body)?,
    })
}

fn account_observation(account: &str, revision: u64, now: i64) -> TestResult<SourceObservation> {
    account_answer(account, revision, now, true)
}

fn account_answer(
    account: &str,
    revision: u64,
    now: i64,
    allowed: bool,
) -> TestResult<SourceObservation> {
    let decision = revision.to_string();
    let body = serde_json::json!({
        "version": 1, "operation": "ReadAccountSecurityV1", "result": "observed",
        "source_authority": SOURCE, "source_revision": revision.to_string(),
        "decision_identity": decision, "source_observed_at": now.to_string(),
        "clock_uncertainty_seconds": "0", "account_id": account,
        "purpose": "platform_security", "scope": "fresh_admission", "allowed": allowed,
        "minimum_valid_generation": "1",
    });
    Ok(SourceObservation {
        source_authority: SOURCE.into(),
        operation: NativeSourceOperation::ReadAccountSecurityV1,
        subject: NativeSourceSubject::account_security(account)?,
        source_revision: revision,
        decision_identity: decision,
        observed_at: now,
        semantic_facts: serde_json::to_vec(&body)?,
    })
}

struct Capture(Option<FreshAdmissionCommitRequestV1>);
impl FreshAdmissionDurabilityPortV1 for Capture {
    fn submit(&mut self, request: &FreshAdmissionCommitRequestV1) -> FreshAdmissionSubmissionV1 {
        self.0 = Some(request.clone());
        FreshAdmissionSubmissionV1::Accepted
    }

    fn reconcile(&mut self, _: &FreshAdmissionOperationV1) -> FreshAdmissionSubmissionV1 {
        FreshAdmissionSubmissionV1::Unavailable
    }
}

/// One account and Character on a ready Channel, not yet logged in.
struct Login {
    h: fixture::Harness,
    signing: SigningKey,
    policy: String,
}

struct Prepared {
    composition: FreshAdmissionComposition,
    request: FreshAdmissionCommitRequestV1,
}

impl Login {
    async fn create(admin: String, tag: &str) -> TestResult<Self> {
        let h = fixture::Harness::create_with_admission_seed(admin, tag, true, false).await?;
        fixture::publish_readiness_for_scope(&h.pool, &h.root, &h.node, 1, fixture::scope()?)
            .await?;
        let now = clock(&h.pool).await?;
        let descriptor = DescriptorRegistration {
            revision: 1,
            facts: vec![1],
            installed_at: now,
        };
        let provenance = FreshStoreProvenance {
            namespace: "renewed-trust-fixture".into(),
            authorization: "renewed-trust-platform-fixture".into(),
            source_authority: SOURCE.into(),
            initialized_at: now,
        };
        assert!(
            h.root
                .record_native_source_descriptor_issuance(
                    SOURCE,
                    descriptor.clone(),
                    Some(provenance.clone()),
                )
                .await?
        );
        h.root
            .initialize_native_admission_source(&h.node, provenance, descriptor)
            .await?;
        Ok(Self {
            h,
            signing: SigningKey::from_bytes(&[31; 32]),
            policy: fixture::WORLD_POLICY_REVISION.into(),
        })
    }

    fn trusted<'a>(&self, key_id: &'a str, revision: u64, observed_at: i64) -> Trust<'a> {
        Trust {
            key_id,
            revision,
            observed_at,
            trusted: true,
            public_key: self.signing.verifying_key().to_bytes(),
        }
    }

    async fn accept(&self, trust: Trust<'_>) -> TestResult {
        Ok(self
            .h
            .root
            .accept_native_source_observation(&self.h.node, trust_observation(trust)?)
            .await?)
    }

    fn subject(&self, key_id: &str) -> TestResult<FreshAdmissionSubject> {
        let RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = fixture::scope()?
        else {
            return Err("the fixture scope is not a Channel".into());
        };
        Ok(FreshAdmissionSubject {
            account_id: canonical_uuid(&id(40)),
            character_id: CharacterId::decode(&id(fixture::CHARACTER)).map_err(debug)?,
            world_id,
            channel_id,
            signing_key_id: key_id.into(),
        })
    }

    /// Read the account anew and compose a login with the stored trust of `key_id`.
    async fn prepare(&self, key_id: &str, account_revision: u64) -> TestResult<Prepared> {
        let subject = self.subject(key_id)?;
        let seal = self.h.recovery.seal_current().map_err(debug)?;
        let authority = self
            .h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let now = clock(&self.h.pool).await?;
        self.h
            .root
            .accept_native_source_observation(
                &self.h.node,
                account_observation(&subject.account_id, account_revision, now)?,
            )
            .await?;
        assert_eq!(
            self.h
                .root
                .publish_fresh_admission_sources(&authority, &self.h.node, &subject, now)
                .await?,
            GuardPublicationDisposition::Applied,
        );
        let composition = self
            .h
            .root
            .compose_fresh_admission(&authority, &self.h.node, &subject)
            .await?;
        let request = self.request(&composition, &subject, now)?;
        Ok(Prepared {
            composition,
            request,
        })
    }

    /// Accept the account answer, publish and compose in one pass.
    async fn compose_observed(
        &self,
        key_id: &str,
        answer: SourceObservation,
    ) -> TestResult<Result<ObservedFreshAdmission>> {
        let seal = self.h.recovery.seal_current().map_err(debug)?;
        let authority = self
            .h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let now = clock(&self.h.pool).await?;
        Ok(self
            .h
            .root
            .compose_observed_fresh_admission(
                &authority,
                &self.h.node,
                &self.subject(key_id)?,
                answer,
                now,
            )
            .await)
    }

    /// Revision and answer of the stored account floor.
    async fn account_floor(&self) -> TestResult<Option<(String, bool)>> {
        let row: Option<(String, Vec<u8>)> = sqlx::query_as(
            "SELECT source_revision::text, semantic_facts \
             FROM game_durability_native_source_floors \
             WHERE floor_subject = $1 AND signing_key_id IS NULL",
        )
        .bind(format!("account:{}", canonical_uuid(&id(40))))
        .fetch_optional(&self.h.pool)
        .await?;
        row.map(|(revision, facts)| {
            let facts: serde_json::Value = serde_json::from_slice(&facts)?;
            let allowed = facts["allowed"].as_bool().ok_or("no account answer")?;
            Ok((revision, allowed))
        })
        .transpose()
    }

    fn request(
        &self,
        composition: &FreshAdmissionComposition,
        subject: &FreshAdmissionSubject,
        now: i64,
    ) -> TestResult<FreshAdmissionCommitRequestV1> {
        let header = serde_json::json!({
            "alg": "Ed25519", "kid": subject.signing_key_id, "typ": "oteryn-admission+jwt",
        });
        let payload = serde_json::json!({
            "iss": FRESH_ISSUER, "aud": "urn:oteryn:game:admission", "iat": now, "nbf": now,
            "exp": now + 10, "jti": URL_SAFE_NO_PAD.encode([7; 32]),
            "profile": PRE_ADMISSION_PROFILE, "purpose": "fresh_entry",
            "attempt_ref": canonical_uuid(&id(86)), "account_id": subject.account_id,
            "character_id": canonical_uuid(subject.character_id.as_bytes()),
            "world_id": canonical_uuid(subject.world_id.as_bytes()),
            "channel_id": canonical_uuid(subject.channel_id.as_bytes()),
            "account_security_generation": "1", "route_revision": "route-1",
            "runtime_observation_revision": "runtime-1", "scope_ownership_generation": "1",
            "protocol_major": 1, "transport_profile": 1, "ruleset_revision": "ruleset-1",
            "content_revision": "content-1", "map_revision": "map-1",
            "world_policy_revision": self.policy, "offer_revision": "offer-1",
        });
        let input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.to_string()),
            URL_SAFE_NO_PAD.encode(payload.to_string()),
        );
        let signature = self.signing.sign(input.as_bytes()).to_bytes();
        let token = format!("{input}.{}", URL_SAFE_NO_PAD.encode(signature));
        let facts = verify_fresh_grant_durability_v1(
            &token,
            now,
            &FreshDurabilityTrustContext::from_owning_source(composition),
            &FreshDurabilityCurrentAuthorityV1::from_owning_source(composition),
        )
        .map_err(debug)?;
        let authorization = FreshAdmissionCommitAuthorizationV1::new(
            &facts,
            GameSessionId::decode(&id(fixture::SESSION)).map_err(debug)?,
            AuthenticatedTransportRefV1::decode(&[9; 16]).map_err(debug)?,
            composition,
            now,
        )
        .map_err(debug)?;
        let transition = FreshAdmissionClaimTransitionV1::prepare(composition, &authorization, now)
            .map_err(debug)?;
        let mut flow =
            FreshAdmissionDurabilityFlowV1::begin(authorization, transition).map_err(debug)?;
        let mut capture = Capture(None);
        flow.submit(&mut capture).map_err(debug)?;
        capture.0.ok_or_else(|| "the login did not submit".into())
    }

    async fn commit(&self, login: &Prepared) -> TestResult<FreshAdmissionDurableOutcomeV1> {
        self.commit_observed(login, || {}).await
    }

    /// Commit, and call `inside` while the deciding transaction holds its locks.
    async fn commit_observed(
        &self,
        login: &Prepared,
        inside: impl Fn() + Send + Sync + 'static,
    ) -> TestResult<FreshAdmissionDurableOutcomeV1> {
        let seal = self.h.recovery.seal_current().map_err(debug)?;
        let authority = self
            .h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        Ok(self
            .commit_on(&self.h.root, &authority, login, inside)
            .await?)
    }

    async fn commit_on(
        &self,
        root: &DurabilityRoot,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        login: &Prepared,
        inside: impl Fn() + Send + Sync + 'static,
    ) -> Result<FreshAdmissionDurableOutcomeV1> {
        let policy = self.policy.clone();
        let check: CurrentCapabilityCheck = Arc::new(move |_, generation, current: &str| {
            inside();
            generation == 1 && current == policy
        });
        root.commit_composed_fresh_admission(
            authority,
            &self.h.node,
            &login.composition,
            &login.request,
            check,
        )
        .await
    }

    async fn assert_refused(&self, login: &Prepared, why: &str) -> TestResult {
        let outcome = self.commit(login).await?;
        assert!(
            matches!(
                outcome,
                FreshAdmissionDurableOutcomeV1::RejectedStaleAuthority
            ),
            "{why}: {outcome:?}"
        );
        assert_eq!(
            self.h
                .count("game_durability_fresh_admission_receipts")
                .await?,
            0,
            "{why}"
        );
        Ok(())
    }

    /// Source revision and trust of the published guard of one key.
    async fn guard(&self, key_id: &str) -> TestResult<Option<(u64, bool)>> {
        let row = AdmissionGuardStore::from_root(self.h.root.clone())
            .load(&[trust_key(key_id)])
            .await?
            .pop()
            .flatten();
        Ok(
            match row.map(|row| (row.source.source_revision, row.state)) {
                None => None,
                Some((revision, AdmissionAuthorityGuardStateV1::SigningTrust { trusted, .. })) => {
                    Some((revision, trusted))
                }
                Some(_) => return Err("not a trust guard".into()),
            },
        )
    }

    /// Trust of the committed guard, read without any lock.
    async fn guard_row(&self, key_id: &str) -> TestResult<Option<bool>> {
        Ok(sqlx::query_scalar(
            "SELECT trusted FROM game_durability_admission_signing_trust_guards \
             WHERE key_id = $1",
        )
        .bind(key_id)
        .fetch_optional(&self.h.pool)
        .await?)
    }

    /// Revision of the whole key set.
    async fn floor(&self) -> TestResult<String> {
        Ok(sqlx::query_scalar(
            "SELECT source_revision::text FROM game_durability_native_source_floors \
             WHERE signing_key_id IS NOT NULL",
        )
        .fetch_one(&self.h.pool)
        .await?)
    }

    async fn wait_until(&self, second: i64) -> TestResult {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
        while clock(&self.h.pool).await? < second {
            if tokio::time::Instant::now() > deadline {
                return Err("the database clock does not advance".into());
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        Ok(())
    }

    /// Wait until a pass of this database waits for a lock.
    async fn wait_for_blocked_pass(&self) -> TestResult {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            let blocked: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pg_stat_activity \
                 WHERE datname = current_database() AND wait_event_type = 'Lock')",
            )
            .fetch_one(&self.h.pool)
            .await?;
            if blocked {
                return Ok(());
            }
            if tokio::time::Instant::now() > deadline {
                return Err("no pass waits for a lock".into());
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    async fn renewed_rows(&self) -> TestResult<Vec<(String, String)>> {
        Ok(sqlx::query_as(
            "SELECT source_revision::text, decision_identity \
             FROM game_durability_fresh_admission_renewed_trust",
        )
        .fetch_all(&self.h.pool)
        .await?)
    }
}

/// Run one case on its own database and a stack that fits a whole login.
fn run<F>(tag: &'static str, case: F) -> TestResult
where
    F: AsyncFnOnce(&Login) -> TestResult + Send + 'static,
{
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let result: TestResult = fixture::runtime().and_then(|runtime| {
                runtime.block_on(async move {
                    let login = Login::create(admin, tag).await?;
                    eprintln!("PostgreSQL case {tag}: login fixture ready");
                    let result = case(&login).await;
                    login.h.cleanup().await?;
                    result
                })
            });
            result.map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "the case panicked")?
        .map_err(Into::into)
}

#[test]
fn login_commits_with_newer_trust_that_says_the_same_and_keeps_its_exact_retry() -> TestResult {
    run("trust_renewed", async |login: &Login| {
        let now = clock(&login.h.pool).await?;
        // The newest of the two by number, not by text.
        login.accept(login.trusted(OLD_KEY, 9, now)).await?;
        login.accept(login.trusted(OLD_KEY, 10, now)).await?;
        assert_eq!(login.guard(OLD_KEY).await?, Some((10, true)));
        let prepared = login.prepare(OLD_KEY, 1).await?;

        // Another login renews the trust between this login's composition and its commit.
        login.accept(login.trusted(OLD_KEY, 11, now)).await?;
        assert_eq!(login.guard(OLD_KEY).await?, Some((11, true)));
        // An older observation that arrives late changes nothing.
        login.accept(login.trusted(OLD_KEY, 8, now)).await?;
        assert_eq!(login.guard(OLD_KEY).await?, Some((11, true)));

        let outcome = login.commit(&prepared).await?;
        let FreshAdmissionDurableOutcomeV1::Committed(first) = outcome else {
            return Err(format!("newer trust refused the login: {outcome:?}").into());
        };
        let renewed = vec![("11".to_owned(), "11".to_owned())];
        assert_eq!(login.renewed_rows().await?, renewed);

        login.accept(login.trusted(OLD_KEY, 12, now)).await?;
        let outcome = login.commit(&prepared).await?;
        let FreshAdmissionDurableOutcomeV1::ExistingCommitted(again) = outcome else {
            return Err(format!("the exact retry was not recognised: {outcome:?}").into());
        };
        assert_eq!(first, again);
        assert_eq!(login.renewed_rows().await?, renewed);
        Ok(())
    })
}

#[test]
fn unchanged_trust_leaves_no_renewed_row_and_a_revocation_waits_for_the_commit() -> TestResult {
    run("trust_unchanged", async |login: &Login| {
        let now = clock(&login.h.pool).await?;
        login.accept(login.trusted(OLD_KEY, 10, now)).await?;
        let prepared = login.prepare(OLD_KEY, 1).await?;

        // The revocation starts on a second connection while the commit holds its locks,
        // after the check of the trust.
        let second = DurabilityRoot::connect_test_runtime(&login.h.database.url)?;
        assert!(second.maintain_ready_once().await?);
        let revoked = trust_observation(Trust {
            trusted: false,
            ..login.trusted(OLD_KEY, 11, now)
        })?;
        let checked = Arc::new(tokio::sync::Notify::new());
        let signal = checked.clone();
        let (outcome, revocation) = tokio::join!(
            login.commit_observed(&prepared, move || signal.notify_one()),
            async {
                checked.notified().await;
                second
                    .accept_native_source_observation(&login.h.node, revoked)
                    .await
            },
        );
        let outcome = outcome?;
        assert!(
            matches!(outcome, FreshAdmissionDurableOutcomeV1::Committed(_)),
            "{outcome:?}"
        );
        revocation?;
        assert_eq!(login.guard(OLD_KEY).await?, Some((11, false)));
        assert!(login.renewed_rows().await?.is_empty());
        Ok(())
    })
}

#[test]
fn login_is_refused_when_its_trust_was_revoked_replaced_or_is_too_old() -> TestResult {
    run("trust_refused", async |login: &Login| {
        // Revoked between the composition and the commit.
        let now = clock(&login.h.pool).await?;
        login.accept(login.trusted(OLD_KEY, 10, now)).await?;
        let prepared = login.prepare(OLD_KEY, 1).await?;
        login
            .accept(Trust {
                trusted: false,
                ..login.trusted(OLD_KEY, 11, now)
            })
            .await?;
        login.assert_refused(&prepared, "revoked").await?;

        // Another public key under the same key id.
        let now = clock(&login.h.pool).await?;
        login.accept(login.trusted(OLD_KEY, 12, now)).await?;
        let prepared = login.prepare(OLD_KEY, 2).await?;
        login
            .accept(Trust {
                public_key: SigningKey::from_bytes(&[32; 32]).verifying_key().to_bytes(),
                ..login.trusted(OLD_KEY, 13, now)
            })
            .await?;
        login.assert_refused(&prepared, "key replaced").await?;

        // A newer revision with an older time is a rollback.
        let now = clock(&login.h.pool).await?;
        login.accept(login.trusted(OLD_KEY, 14, now)).await?;
        let prepared = login.prepare(OLD_KEY, 3).await?;
        login.accept(login.trusted(OLD_KEY, 15, now - 1)).await?;
        login.assert_refused(&prepared, "time rolled back").await?;

        // The renewal does not extend the five seconds of the composed observation. The
        // account is read two seconds later, so that it is still young enough.
        let observed_at = clock(&login.h.pool).await?;
        login
            .accept(login.trusted(OLD_KEY, 16, observed_at))
            .await?;
        login.wait_until(observed_at + 2).await?;
        let prepared = login.prepare(OLD_KEY, 4).await?;
        login
            .accept(login.trusted(OLD_KEY, 17, observed_at + 2))
            .await?;
        assert_eq!(login.guard(OLD_KEY).await?, Some((17, true)));
        login.wait_until(observed_at + 6).await?;
        login
            .assert_refused(&prepared, "older than five seconds")
            .await?;
        assert!(login.renewed_rows().await?.is_empty());
        Ok(())
    })
}

#[test]
fn login_with_the_old_key_commits_after_a_key_change_until_that_key_is_revoked() -> TestResult {
    run("trust_two_keys", async |login: &Login| {
        let now = clock(&login.h.pool).await?;
        login.accept(login.trusted(OLD_KEY, 10, now)).await?;
        login.accept(login.trusted(NEW_KEY, 12, now)).await?;
        assert_eq!(login.guard(OLD_KEY).await?, Some((10, true)));
        assert_eq!(login.guard(NEW_KEY).await?, Some((12, true)));

        // The revocation of the old key arrives after the newer observation of the new key.
        let prepared = login.prepare(OLD_KEY, 1).await?;
        login
            .accept(Trust {
                trusted: false,
                ..login.trusted(OLD_KEY, 11, now)
            })
            .await?;
        assert_eq!(login.floor().await?, "12", "the set may not roll back");
        assert_eq!(login.guard(OLD_KEY).await?, Some((11, false)));
        assert_eq!(login.guard(NEW_KEY).await?, Some((12, true)));
        login.assert_refused(&prepared, "late revocation").await?;

        // Equal revision with other content is refused, also below the revision of the set.
        assert!(login.accept(login.trusted(OLD_KEY, 11, now)).await.is_err());
        assert!(login.accept(login.trusted(OLD_KEY, 12, now)).await.is_err());

        // Both keys are trusted again. The old one logs in although the new one was read last.
        let now = clock(&login.h.pool).await?;
        login.accept(login.trusted(OLD_KEY, 13, now)).await?;
        let old = login.prepare(OLD_KEY, 2).await?;
        login.accept(login.trusted(NEW_KEY, 14, now)).await?;
        let outcome = login.commit(&old).await?;
        assert!(
            matches!(outcome, FreshAdmissionDurableOutcomeV1::Committed(_)),
            "{outcome:?}"
        );
        assert!(login.renewed_rows().await?.is_empty());
        Ok(())
    })
}

#[test]
fn search_for_an_unknown_key_uses_the_index_over_a_long_history() -> TestResult {
    run("trust_history", async |login: &Login| {
        let subject = length_bound_tuple(
            "trust",
            &[FRESH_ISSUER, PRE_ADMISSION_PROFILE, FRESH_KEY_PURPOSE],
        );
        // One key and many accounts: the shape in which the primary key looks cheapest.
        sqlx::query(
            "INSERT INTO game_durability_native_source_observation_history \
             SELECT 1, $1, 'ReadFreshSigningTrustV1', $2, $2 || ':' || $3, $3, revision, \
                    'trust-' || revision, 1, '\\x01'::bytea \
             FROM generate_series(1, 20000) AS revision \
             UNION ALL \
             SELECT 1, $1, 'ReadAccountSecurityV1', 'account:' || account, 'account:' || account, \
                    NULL, 1, 'account', 1, '\\x01'::bytea \
             FROM generate_series(1, 20000) AS account",
        )
        .bind(SOURCE)
        .bind(&subject)
        .bind(OLD_KEY)
        .execute(&login.h.pool)
        .await?;
        sqlx::query("ANALYZE game_durability_native_source_observation_history")
            .execute(&login.h.pool)
            .await?;
        // The server may plan the statement for the given key or once for all keys.
        let for_key: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "EXPLAIN {NEWEST_TRUST_OBSERVATION}"
        )))
        .bind(SOURCE)
        .bind(&subject)
        .bind("key-unknown")
        .fetch_all(&login.h.pool)
        .await?;
        let for_all = sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
            "EXPLAIN (GENERIC_PLAN) {NEWEST_TRUST_OBSERVATION}"
        )))
        .fetch_all(&login.h.pool)
        .await?
        .iter()
        .map(|row| row.try_get(0))
        .collect::<std::result::Result<Vec<String>, sqlx::Error>>()?;
        for plan in [for_key.join("\n"), for_all.join("\n")] {
            assert!(
                plan.contains("game_native_observation_newest_per_key")
                    && plan.contains("signing_key_id = ")
                    && !plan.contains("Filter")
                    && !plan.contains("Sort"),
                "{plan}"
            );
        }
        let now = clock(&login.h.pool).await?;
        login.accept(login.trusted(NEW_KEY, 20_001, now)).await?;
        let refused = login.prepare("key-unknown", 1).await;
        assert!(refused.is_err(), "an unknown key was composed");
        login.prepare(NEW_KEY, 2).await?;
        Ok(())
    })
}

#[test]
fn login_composed_in_one_pass_commits_and_an_exact_replay_changes_nothing() -> TestResult {
    run("one_pass", async |login: &Login| {
        let now = clock(&login.h.pool).await?;
        login.accept(login.trusted(OLD_KEY, 10, now)).await?;
        let subject = login.subject(OLD_KEY)?;
        let answer = account_observation(&subject.account_id, 1, now)?;
        let ObservedFreshAdmission::Composed(first) =
            login.compose_observed(OLD_KEY, answer.clone()).await??
        else {
            return Err("the guards were not published".into());
        };
        // The same answer again, as after a commit with an unknown result.
        let ObservedFreshAdmission::Composed(again) =
            login.compose_observed(OLD_KEY, answer).await??
        else {
            return Err("the replay was not composed".into());
        };
        assert_eq!(first, again);
        assert_eq!(login.account_floor().await?, Some(("1".into(), true)));

        // Not `now`: the guards have the time of their composition, which may be later.
        let request = login.request(&first, &subject, clock(&login.h.pool).await?)?;
        let outcome = login
            .commit(&Prepared {
                composition: *first,
                request,
            })
            .await?;
        assert!(
            matches!(outcome, FreshAdmissionDurableOutcomeV1::Committed(_)),
            "{outcome:?}"
        );
        Ok(())
    })
}

#[test]
fn account_refusal_is_kept_when_its_login_cannot_be_composed() -> TestResult {
    run("one_pass_refused", async |login: &Login| {
        let now = clock(&login.h.pool).await?;
        login.accept(login.trusted(OLD_KEY, 10, now)).await?;
        let prepared = login.prepare(OLD_KEY, 1).await?;
        let account = login.subject(OLD_KEY)?.account_id;

        // No trust is stored for this key, so nothing is composed.
        let refused = account_answer(&account, 2, now, false)?;
        assert!(login.compose_observed(NEW_KEY, refused).await?.is_err());
        assert_eq!(login.account_floor().await?, Some(("2".into(), false)));
        login
            .assert_refused(&prepared, "the account was refused after the composition")
            .await?;

        // An older answer that arrives late does not bring the account back.
        let late = account_observation(&account, 1, now)?;
        let _ = login.compose_observed(OLD_KEY, late).await?;
        assert_eq!(login.account_floor().await?, Some(("2".into(), false)));

        // The answer of another operation is not an account answer.
        let trust = trust_observation(login.trusted(NEW_KEY, 11, now))?;
        assert!(login.compose_observed(NEW_KEY, trust).await?.is_err());
        assert_eq!(login.guard(NEW_KEY).await?, None);
        Ok(())
    })
}

const SHARE_TRUST: &str =
    "SELECT pg_advisory_xact_lock_shared(hashtextextended('oteryn:fresh-signing-trust', 0))";
const HOLD_TRUST: &str =
    "SELECT pg_advisory_xact_lock(hashtextextended('oteryn:fresh-signing-trust', 0))";
const SHARE_REGISTRATION: &str = "SELECT source_authority \
     FROM game_durability_native_source_registration WHERE registration_id = 1 FOR SHARE";

#[test]
fn logins_share_the_trust_and_its_writer_has_it_alone() -> TestResult {
    run("trust_lock", async |login: &Login| {
        let now = clock(&login.h.pool).await?;
        login.accept(login.trusted(OLD_KEY, 10, now)).await?;
        let account = login.subject(OLD_KEY)?.account_id;

        // Another login is between its lock of the trust and its commit.
        let mut other = login.h.pool.begin().await?;
        sqlx::query(SHARE_TRUST).execute(&mut *other).await?;
        sqlx::query(SHARE_REGISTRATION).execute(&mut *other).await?;
        let composed = login
            .compose_observed(OLD_KEY, account_observation(&account, 1, now)?)
            .await??;
        assert!(matches!(composed, ObservedFreshAdmission::Composed(_)));
        let revoked = Trust {
            trusted: false,
            ..login.trusted(OLD_KEY, 11, now)
        };
        let (accepted, released) = tokio::join!(login.accept(revoked), async {
            login.wait_for_blocked_pass().await?;
            assert_eq!(login.guard_row(OLD_KEY).await?, Some(true));
            other.commit().await?;
            TestResult::Ok(())
        });
        released?;
        accepted?;
        assert_eq!(login.guard(OLD_KEY).await?, Some((11, false)));

        // A login that starts while the trust is written waits and reads the new one.
        let mut writer = login.h.pool.begin().await?;
        sqlx::query(HOLD_TRUST).execute(&mut *writer).await?;
        let (composed, released) = tokio::join!(
            login.compose_observed(OLD_KEY, account_observation(&account, 2, now)?),
            async {
                login.wait_for_blocked_pass().await?;
                writer.commit().await?;
                TestResult::Ok(())
            },
        );
        released?;
        let ObservedFreshAdmission::Composed(composed) = composed?? else {
            return Err("the login was not composed".into());
        };
        assert!(
            login
                .request(&composed, &login.subject(OLD_KEY)?, now)
                .is_err()
        );
        Ok(())
    })
}

#[test]
fn account_answer_waits_only_for_a_login_of_the_same_account() -> TestResult {
    run("account_floor_lock", async |login: &Login| {
        let now = clock(&login.h.pool).await?;
        let account = login.subject(OLD_KEY)?.account_id;
        let accept = async |account: &str, revision, allowed| {
            login
                .h
                .root
                .accept_native_source_observation(
                    &login.h.node,
                    account_answer(account, revision, now, allowed)?,
                )
                .await?;
            TestResult::Ok(())
        };
        accept(&account, 1, true).await?;

        // A login read this account and has not committed yet.
        let mut reader = login.h.pool.begin().await?;
        sqlx::query(SHARE_REGISTRATION)
            .execute(&mut *reader)
            .await?;
        sqlx::query(
            "SELECT source_revision FROM game_durability_native_source_floors \
             WHERE floor_subject = $1 FOR SHARE",
        )
        .bind(format!("account:{account}"))
        .execute(&mut *reader)
        .await?;
        accept(&canonical_uuid(&id(41)), 1, true).await?;
        let (accepted, released) = tokio::join!(accept(&account, 2, false), async {
            login.wait_for_blocked_pass().await?;
            assert_eq!(login.account_floor().await?, Some(("1".into(), true)));
            reader.commit().await?;
            TestResult::Ok(())
        });
        released?;
        accepted?;
        assert_eq!(login.account_floor().await?, Some(("2".into(), false)));
        Ok(())
    })
}

#[test]
fn login_publishes_a_trust_that_its_own_acceptance_could_not_publish() -> TestResult {
    run("trust_behind", async |login: &Login| {
        // Platform's clock is ahead, so the acceptance keeps the trust without a guard.
        let ahead = clock(&login.h.pool).await? + 2;
        login.accept(login.trusted(OLD_KEY, 10, ahead)).await?;
        assert_eq!(login.guard(OLD_KEY).await?, None);
        login.wait_until(ahead).await?;
        let account = login.subject(OLD_KEY)?.account_id;
        let composed = login
            .compose_observed(OLD_KEY, account_observation(&account, 1, ahead)?)
            .await??;
        assert!(matches!(composed, ObservedFreshAdmission::Composed(_)));
        assert_eq!(login.guard(OLD_KEY).await?, Some((10, true)));
        Ok(())
    })
}

#[test]
fn first_trust_from_two_connections_ends_with_the_newer_one() -> TestResult {
    run("trust_first_rows", async |login: &Login| {
        let now = clock(&login.h.pool).await?;
        let second = DurabilityRoot::connect_test_runtime(&login.h.database.url)?;
        assert!(second.maintain_ready_once().await?);
        let (older, newer) = tokio::join!(
            login.accept(login.trusted(OLD_KEY, 10, now)),
            second.accept_native_source_observation(
                &login.h.node,
                trust_observation(login.trusted(OLD_KEY, 11, now))?,
            ),
        );
        older?;
        newer?;
        assert_eq!(login.floor().await?, "11");
        assert_eq!(login.guard(OLD_KEY).await?, Some((11, true)));
        Ok(())
    })
}

#[test]
fn revocation_gets_through_a_stream_of_logins() -> TestResult {
    run("trust_stream", async |login: &Login| {
        let now = clock(&login.h.pool).await?;
        login.accept(login.trusted(OLD_KEY, 10, now)).await?;
        let account = login.subject(OLD_KEY)?.account_id;
        let second = DurabilityRoot::connect_test_runtime(&login.h.database.url)?;
        assert!(second.maintain_ready_once().await?);
        let revoked = trust_observation(Trust {
            trusted: false,
            ..login.trusted(OLD_KEY, 11, now)
        })?;
        let done = std::sync::atomic::AtomicBool::new(false);
        let composed = std::sync::atomic::AtomicU64::new(0);
        // The first error ends both sides, so a failed stream is not waited for.
        tokio::try_join!(
            async {
                while !done.load(Ordering::Relaxed) {
                    let revision = composed.fetch_add(1, Ordering::Relaxed) + 1;
                    let answer = account_observation(&account, revision, now)?;
                    let _ = login.compose_observed(OLD_KEY, answer).await??;
                }
                TestResult::Ok(())
            },
            async {
                // The stream runs before the revocation asks for the trust.
                while composed.load(Ordering::Relaxed) < 3 {
                    tokio::task::yield_now().await;
                }
                let accepted = second
                    .accept_native_source_observation(&login.h.node, revoked)
                    .await;
                done.store(true, Ordering::Relaxed);
                accepted?;
                TestResult::Ok(())
            },
        )?;
        assert_eq!(login.guard(OLD_KEY).await?, Some((11, false)));
        Ok(())
    })
}
