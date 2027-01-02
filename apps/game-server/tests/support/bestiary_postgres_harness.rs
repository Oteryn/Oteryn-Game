// Shared PostgreSQL 18.6 harness for the CHARM-2 Bestiary cases: one
// bootstrapped Character (41) on a live Channel session (50) in World 42 /
// Channel 43, held by node 1 at scope ownership generation 1. Every wrapper
// provides the same path-loaded crate root.

use crate::character_recovery_fence::CharacterRecoveryStore;
use crate::domain::progression::ProgressionRevisionContext;
use crate::domain::{CharacterId, CharacterRevision};
use crate::durability::admission_authority_guards::GuardPublicationDisposition;
use crate::durability::character_authority::CharacterAuthorityError;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentError, AssignmentOutcome, AssignmentRequest, BootstrapSecret,
    ControlActor, LaunchBinding, NodeIncarnationProof, OperationKey, RegistrationError,
    RuntimeScopeAssignmentWriter,
};
use crate::durability::{DB_PASS_DEADLINE, DurabilityError, DurabilityRoot, ROOT_RECOVERY_WINDOW};
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityGuardStateV1,
    AdmissionAuthorityOwningPublisherV1, AdmissionAuthorityPublicationChangeV1,
    AdmissionAuthorityPublicationErrorV1, AdmissionAuthorityPublicationV1,
    AdmissionPublicationPreconditionV1, AdmissionPublicationPurposeV1,
    AdmissionPublicationSourceV1,
};
use crate::foundation::{
    ChannelId, ConnectionGeneration, RuntimeScopeRefV1, ScopeOwnershipGeneration, WorldId,
};
use sqlx::{Connection, Executor};

pub(crate) type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

pub(crate) const CHARACTER: u8 = 41;
pub(crate) const WORLD: u8 = 42;
pub(crate) const CHANNEL: u8 = 43;
pub(crate) const SESSION: u8 = 50;
pub(crate) const WORLD_POLICY_REVISION: &str = "policy-1";

pub(crate) fn id(seed: u8) -> [u8; 16] {
    [
        seed, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, seed,
    ]
}

pub(crate) fn debug<E: std::fmt::Debug>(error: E) -> String {
    format!("{error:?}")
}

pub(crate) fn configured_admin() -> Option<String> {
    match std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") {
        Ok(value) => Some(value),
        Err(_) => {
            eprintln!(
                "PRE-ROUTING / NONCANONICAL: OTERYN_TEST_POSTGRES_ADMIN_URL is not configured"
            );
            None
        }
    }
}

pub(crate) fn runtime() -> TestResult<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?)
}

#[derive(Clone)]
pub(crate) struct Database {
    admin_url: String,
    name: String,
    pub(crate) url: String,
}

impl Database {
    pub(crate) async fn create(
        admin_url: String,
        name: &str,
        migrator: &sqlx::migrate::Migrator,
    ) -> TestResult<Self> {
        if !admin_url.starts_with("postgresql://oteryn_test_admin:")
            || !admin_url.rsplit_once('@').is_some_and(|(_, host)| {
                host.strip_prefix("127.0.0.1:")
                    .and_then(|rest| rest.strip_suffix("/postgres"))
                    .is_some_and(|port| {
                        port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
                    })
            })
        {
            return Err("unsafe PostgreSQL test admin URL".into());
        }
        let suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let name = format!("bp_{name}_{suffix}");
        let mut admin = sqlx::PgConnection::connect(&admin_url).await?;
        admin
            .execute(sqlx::query(sqlx::AssertSqlSafe(format!(
                "CREATE DATABASE {name}"
            ))))
            .await?;
        let prefix = admin_url
            .strip_suffix("/postgres")
            .ok_or("invalid admin URL")?;
        let url = format!("{prefix}/{name}");
        let migration_url = url.clone();
        let migrated: TestResult = async move {
            admin.close().await?;
            let mut connection = sqlx::PgConnection::connect(&migration_url).await?;
            let version: String = sqlx::query_scalar("SHOW server_version_num")
                .fetch_one(&mut connection)
                .await?;
            if version != oteryn_gameplay_durability::CANONICAL_POSTGRES_SERVER_VERSION_NUM {
                return Err("canonical target is PostgreSQL 18.6".into());
            }
            migrator.run(&mut connection).await?;
            connection.close().await?;
            Ok(())
        }
        .await;
        let database = Self {
            admin_url,
            name,
            url,
        };
        match migrated {
            Ok(()) => Ok(database),
            failure => {
                database.cleanup().await?;
                Err(format!("PostgreSQL migration setup failed: {failure:?}").into())
            }
        }
    }

    pub(crate) async fn cleanup(self) -> TestResult {
        let mut admin = sqlx::PgConnection::connect(&self.admin_url).await?;
        admin
            .execute(sqlx::query(sqlx::AssertSqlSafe(format!(
                "DROP DATABASE {} WITH (FORCE)",
                self.name
            ))))
            .await?;
        admin.close().await?;
        Ok(())
    }
}

fn fence_path(database: &str) -> std::path::PathBuf {
    std::env::temp_dir()
        .join(format!(
            "oteryn-bestiary-progress-parent-{}",
            std::process::id()
        ))
        .join(database)
}

fn create_fence_directory(retained: &std::path::Path) -> TestResult {
    use std::os::unix::fs::PermissionsExt;

    let parent = retained.parent().ok_or("fixture recovery parent")?;
    std::fs::create_dir_all(parent)?;
    std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))?;
    std::fs::create_dir(retained)?;
    std::fs::set_permissions(retained, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

fn remove_fence(retained: &std::path::Path) -> TestResult {
    match std::fs::remove_dir_all(retained) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

// Only use this for setup steps whose exact request can be replayed after a lost COMMIT.
async fn replay_setup<T, E: std::fmt::Debug>(
    root: &DurabilityRoot,
    step: &str,
    transient: impl Fn(&E) -> bool,
    mut operation: impl AsyncFnMut() -> Result<T, E>,
) -> TestResult<T> {
    use tokio::time::{Instant, sleep, timeout_at};
    let deadline = Instant::now() + ROOT_RECOVERY_WINDOW;
    loop {
        let error = match operation().await {
            Ok(value) => return Ok(value),
            Err(error) => error,
        };
        // Leave a full ordinary pass for an exact replay. Cancelling it could
        // lose another COMMIT acknowledgment.
        let retry_by = deadline - DB_PASS_DEADLINE;
        if !transient(&error)
            || timeout_at(retry_by, async {
                let _ = root.await_ready().await;
                sleep(std::time::Duration::from_millis(10)).await;
            })
            .await
            .is_err()
            || Instant::now() >= retry_by
        {
            return Err(format!("{step}: {error:?}").into());
        }
    }
}

fn setup_transient(error: &DurabilityError) -> bool {
    matches!(
        error,
        DurabilityError::RootNotReady
            | DurabilityError::RootPassDeadlineExceeded
            | DurabilityError::CommitOutcomeUnknown
            | DurabilityError::Database(crate::durability::SqlxFailureClass::RetryableStatement)
    )
}

fn registration_transient(error: &RegistrationError) -> bool {
    matches!(error, RegistrationError::Unavailable(inner) if setup_transient(inner))
}

fn assignment_transient(error: &AssignmentError) -> bool {
    matches!(error, AssignmentError::Unavailable(inner) if setup_transient(inner))
}

pub(crate) async fn register(root: &DurabilityRoot, tag: u8) -> TestResult<NodeIncarnationProof> {
    let secret = BootstrapSecret::from_bytes([tag; 32]);
    let launch = LaunchBinding::new(&format!("bestiary-launch-{tag}")).map_err(debug)?;
    let node = crate::foundation::NodeId::decode(&id(tag)).map_err(debug)?;
    replay_setup(
        root,
        "bootstrap authorization",
        registration_transient,
        async || {
            root.issue_node_bootstrap_authorization(&secret, &launch, None)
                .await
        },
    )
    .await?;
    replay_setup(
        root,
        "node registration",
        registration_transient,
        async || root.register_node_incarnation(&secret, &launch, node).await,
    )
    .await
}

pub(crate) fn scope() -> TestResult<RuntimeScopeRefV1> {
    Ok(RuntimeScopeRefV1::channel(
        WorldId::decode(&id(WORLD)).map_err(debug)?,
        ChannelId::decode(&id(CHANNEL)).map_err(debug)?,
    ))
}

pub(crate) struct Harness {
    pub(crate) database: Database,
    pub(crate) root: DurabilityRoot,
    pub(crate) pool: sqlx::PgPool,
    pub(crate) recovery: CharacterRecoveryStore,
    retained: std::path::PathBuf,
    pub(crate) node: NodeIncarnationProof,
    pub(crate) writer: RuntimeScopeAssignmentWriter,
}

impl Harness {
    /// APP-1 uses the unchanged native fixture and only the installed SQLx migration.
    /// No private SQL include or additional schema execution is permitted here.
    /// CP D1112 installs 0093 with its registered owner and recovery integration.
    #[allow(
        dead_code,
        reason = "only the APP-1 native target needs migration 0093"
    )]
    pub(crate) async fn create_appearance(admin: String, tag: &str) -> TestResult<Self> {
        // Resolve the real migration before constructing any recovery/admission authority.
        // Database::create runs this same embedded migrator before opening the native root.
        let expected_checksum = oteryn_gameplay_durability::GAME_MIGRATOR
            .iter()
            .find(|migration| migration.version == 93)
            .map(|migration| migration.checksum.to_vec())
            .ok_or("APP-1 requires migration 0093 in the actual SQLx migrator")?;
        let harness = Self::create(admin, tag, true).await?;
        let installed: Option<(Vec<u8>, bool)> =
            sqlx::query_as("SELECT checksum, success FROM _sqlx_migrations WHERE version = 93")
                .fetch_optional(&harness.pool)
                .await?;
        if installed != Some((expected_checksum, true)) {
            return Err("APP-1 requires installed SQLx migration 0093 with exact checksum".into());
        }
        Ok(harness)
    }

    /// `initialized`: seed the typed progression row at revision one (level
    /// 50, 1000 experience) instead of leaving the Character bootstrap-only.
    pub(crate) async fn create(admin: String, tag: &str, initialized: bool) -> TestResult<Self> {
        Self::create_with_admission_seed(admin, tag, initialized, true).await
    }

    /// Omit legacy session/readiness rows when a caller commits typed fresh admission.
    pub(crate) async fn create_with_admission_seed(
        admin: String,
        tag: &str,
        initialized: bool,
        seed_session: bool,
    ) -> TestResult<Self> {
        Self::create_fixture(admin, tag, initialized, seed_session, None).await
    }
    /// An offline character with progression that chose `vocation` when it was created. Without
    /// one it still has to choose in the game, so it cannot move to another World.
    pub(crate) async fn create_offline_with_vocation(
        admin: String,
        tag: &str,
        vocation: &'static str,
    ) -> TestResult<Self> {
        Self::create_fixture(admin, tag, true, false, Some(vocation)).await
    }

    #[cfg(test)]
    #[allow(
        dead_code,
        reason = "only the qualification provenance case seeds bootstrap v4"
    )]
    pub(crate) async fn create_with_bootstrap_vocation(
        admin: String,
        tag: &str,
        vocation: &'static str,
    ) -> TestResult<Self> {
        Self::create_fixture(admin, tag, false, true, Some(vocation)).await
    }

    async fn create_fixture(
        admin: String,
        tag: &str,
        initialized: bool,
        seed_session: bool,
        birth_vocation: Option<&'static str>,
    ) -> TestResult<Self> {
        Self::create_with_recovery_opener(
            admin,
            tag,
            initialized,
            seed_session,
            birth_vocation,
            |path| {
                CharacterRecoveryStore::open(path, "character-primary", "game-ops")
                    .map_err(|error| debug(error).into())
            },
        )
        .await
    }

    async fn create_with_recovery_opener(
        admin: String,
        tag: &str,
        initialized: bool,
        seed_session: bool,
        birth_vocation: Option<&'static str>,
        open: impl FnOnce(&std::path::Path) -> TestResult<CharacterRecoveryStore> + 'static,
    ) -> TestResult<Self> {
        let database =
            Database::create(admin, tag, &oteryn_gameplay_durability::GAME_MIGRATOR).await?;
        let cleanup = database.clone();
        let retained = fence_path(&database.name);
        let setup_path = retained.clone();
        let setup = tokio::task::LocalSet::new()
            .run_until(async move {
                tokio::task::spawn_local(async move {
                    Self::create_on_database(
                        database,
                        setup_path,
                        initialized,
                        seed_session,
                        birth_vocation,
                        open,
                    )
                    .await
                    .map_err(|error| error.to_string())
                })
                .await
            })
            .await;
        let failure: Box<dyn std::error::Error> = match setup {
            Ok(Ok(harness)) => return Ok(harness),
            Ok(Err(failure)) => format!("PostgreSQL native setup failed: {failure}").into(),
            Err(failure) => failure.into(),
        };
        let cleanup = cleanup.cleanup().await.and(remove_fence(&retained));
        match cleanup {
            Ok(()) => Err(failure),
            Err(cleanup) => Err(format!("{failure}; fixture teardown failed: {cleanup}").into()),
        }
    }

    async fn create_on_database(
        database: Database,
        retained: std::path::PathBuf,
        initialized: bool,
        seed_session: bool,
        birth_vocation: Option<&str>,
        open: impl FnOnce(&std::path::Path) -> TestResult<CharacterRecoveryStore>,
    ) -> TestResult<Self> {
        let root = DurabilityRoot::connect_test_runtime(&database.url)?;
        assert!(root.maintain_ready_once().await?);
        let pool = sqlx::PgPool::connect(&database.url).await?;
        create_fence_directory(&retained)?;
        let recovery = open(&retained)?;
        {
            let fresh = recovery.authorize_fresh_store(id(10), 100).map_err(debug)?;
            replay_setup(
                &root,
                "fresh Character recovery",
                |error| matches!(error, CharacterAuthorityError::Unavailable(inner) if setup_transient(inner)),
                async || root.admit_fresh_character_recovery(&fresh).await,
            ).await?;
        }
        let node = register(&root, 1).await?;
        seed_character(&pool, initialized, seed_session, birth_vocation).await?;
        sqlx::query(
            "INSERT INTO game_control_scope_grants \
             (control_role, world_id, channel_id, operation) \
             SELECT session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, operation \
               FROM unnest(ARRAY[1, 2, 3]::SMALLINT[]) AS operation",
        )
        .bind(id(WORLD).as_slice())
        .bind(id(CHANNEL).as_slice())
        .execute(&pool)
        .await?;
        let writer = replay_setup(
            &root,
            "assignment writer",
            assignment_transient,
            async || RuntimeScopeAssignmentWriter::open(root.clone(), "bestiary-writer").await,
        )
        .await?;
        let outcome = writer
            .submit(&AssignmentRequest {
                operation_key: OperationKey::from_bytes([7_u8; 32]),
                actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
                command: AssignmentCommand::Assign {
                    scope: scope()?,
                    target: node.fact(),
                },
            })
            .await
            .map_err(debug)?;
        let AssignmentOutcome::Committed(assignment) = outcome else {
            return Err(format!("unexpected assignment outcome: {outcome:?}").into());
        };
        assert_eq!(assignment.assignment.ownership_generation, 1);
        if seed_session {
            publish_readiness(&pool, &root, &node, 1).await?;
        }
        Ok(Self {
            database,
            root,
            pool,
            recovery,
            retained,
            node,
            writer,
        })
    }

    #[cfg(test)]
    #[allow(dead_code, reason = "run by the Dispatch fixture failure regression")]
    pub(crate) async fn verify_recovery_open_cleanup(admin: String) -> TestResult {
        use std::os::unix::fs::PermissionsExt;

        let tag = format!("recovery_open_{}", std::process::id());
        let opened_path = std::rc::Rc::new(std::cell::OnceCell::new());
        let observed = opened_path.clone();
        let failure = Self::create_with_recovery_opener(
            admin.clone(),
            &tag,
            true,
            false,
            None,
            move |path| {
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o722))?;
                assert!(observed.set(path.to_owned()).is_ok());
                CharacterRecoveryStore::open(path, "character-primary", "game-ops")
                    .map_err(|error| debug(error).into())
            },
        )
        .await;
        let failure = match failure {
            Ok(harness) => {
                harness.cleanup().await?;
                return Err("recovery store accepted a group-writable directory".into());
            }
            Err(error) => error,
        };
        assert_eq!(
            failure.to_string(),
            "PostgreSQL native setup failed: Unavailable"
        );
        let retained = opened_path
            .get()
            .ok_or("setup never reached recovery open")?;
        let mut observer = sqlx::PgConnection::connect(&admin).await?;
        let database_present: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pg_database WHERE starts_with(datname, $1))",
        )
        .bind(format!("bp_{tag}_"))
        .fetch_one(&mut observer)
        .await?;
        let recovery_present = retained.exists();
        if recovery_present {
            std::fs::remove_dir_all(retained)?;
        }
        assert!(
            !database_present,
            "failed setup left its PostgreSQL database"
        );
        assert!(
            !recovery_present,
            "failed setup left its recovery directory"
        );
        Ok(())
    }

    pub(crate) async fn count(&self, relation: &str) -> TestResult<i64> {
        Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM {relation}"
        )))
        .fetch_one(&self.pool)
        .await?)
    }

    /// The policy revision carried by the readiness publication for this fixture's scope.
    pub(crate) async fn readiness_world_policy_revision(&self) -> TestResult<String> {
        let key = AdmissionAuthorityGuardKeyV1::Runtime(scope()?);
        let publication =
            crate::durability::admission_authority_guards::AdmissionGuardStore::from_root(
                self.root.clone(),
            )
            .load(std::slice::from_ref(&key))
            .await
            .map_err(debug)?
            .pop()
            .flatten()
            .ok_or("runtime readiness publication")?;
        let AdmissionAuthorityGuardStateV1::Runtime {
            world_policy_revision,
            ..
        } = publication.state
        else {
            return Err("runtime readiness state".into());
        };
        Ok(world_policy_revision)
    }

    pub(crate) async fn root_revision(&self) -> TestResult<String> {
        Ok(sqlx::query_scalar(
            "SELECT character_revision::text FROM game_character_roots \
              WHERE character_id = encode($1,'hex')::uuid",
        )
        .bind(id(CHARACTER).as_slice())
        .fetch_one(&self.pool)
        .await?)
    }

    pub(crate) async fn cleanup(self) -> TestResult {
        drop(self.writer);
        self.pool.close().await;
        self.database
            .cleanup()
            .await
            .and(remove_fence(&self.retained))
    }

    #[cfg(test)]
    #[allow(
        dead_code,
        reason = "only a case that boots a whole node opens it again"
    )]
    pub(crate) fn recovery_directory(&self) -> &std::path::Path {
        &self.retained
    }
}

fn bootstrap_binding(birth_vocation: Option<&str>) -> Vec<u8> {
    let mut binding = vec![if birth_vocation.is_some() { 4 } else { 3 }];
    binding.extend_from_slice(&id(31));
    binding.extend_from_slice(&1_i64.to_be_bytes());
    binding.extend_from_slice(&id(30));
    binding.extend_from_slice(&id(40));
    binding.extend_from_slice(&id(WORLD));
    binding.extend_from_slice(&1_i64.to_be_bytes());
    binding.extend_from_slice(&120_i64.to_be_bytes());
    for value in ["profile-1", "ruleset-1", "content-1", "starter-1"] {
        let length = u16::try_from(value.len()).unwrap_or(u16::MAX);
        binding.extend_from_slice(&length.to_be_bytes());
        binding.extend_from_slice(value.as_bytes());
    }
    // Contract version 3 retains the name binding and appends creation sex (APP-3).
    binding.extend_from_slice(&12_u16.to_be_bytes());
    binding.extend_from_slice(b"Fixture Hero");
    binding.push(2); // Authenticated creation sex: Male.
    if let Some(vocation) = birth_vocation {
        binding.push(u8::try_from(vocation.len()).unwrap_or(u8::MAX));
        binding.extend_from_slice(vocation.as_bytes());
    }
    binding
}

// LOOP-GROUND-1 not-ready writer case and this bootstrap share one genuine issuer.
#[path = "ground_native_readiness_enforcement.rs"]
pub(crate) mod ground_native_readiness_enforcement;

struct RuntimeReadiness(AdmissionAuthorityPublicationChangeV1);

impl crate::foundation::fnd04_verifier::fresh_source_sealed::Sealed for RuntimeReadiness {}

impl AdmissionAuthorityOwningPublisherV1 for RuntimeReadiness {
    fn resolve_publication(
        &self,
        _now: i64,
    ) -> Result<Vec<AdmissionAuthorityPublicationChangeV1>, AdmissionAuthorityPublicationErrorV1>
    {
        Ok(vec![self.0.clone()])
    }
}

async fn publish_readiness(
    pool: &sqlx::PgPool,
    root: &DurabilityRoot,
    node: &NodeIncarnationProof,
    ownership_generation: u64,
) -> TestResult {
    publish_readiness_for_scope(pool, root, node, ownership_generation, scope()?).await
}

/// Reuse the same genuine readiness issuer for an explicitly assigned test scope.
pub(crate) async fn publish_readiness_for_scope(
    pool: &sqlx::PgPool,
    root: &DurabilityRoot,
    node: &NodeIncarnationProof,
    ownership_generation: u64,
    scope: RuntimeScopeRefV1,
) -> TestResult {
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM statement_timestamp()))::bigint")
            .fetch_one(pool)
            .await?;
    let key = AdmissionAuthorityGuardKeyV1::Runtime(scope);
    let previous =
        crate::durability::admission_authority_guards::AdmissionGuardStore::from_root(root.clone())
            .load(std::slice::from_ref(&key))
            .await
            .map_err(debug)?
            .pop()
            .flatten();
    let (precondition, publication_revision, source_revision) = match previous {
        Some(previous) => {
            if previous.source.source_observed_at > now {
                return Err("test readiness clock regressed".into());
            }
            (
                AdmissionPublicationPreconditionV1::CompareAndSet {
                    expected_publication_revision: previous.publication_revision,
                },
                previous
                    .publication_revision
                    .checked_add(1)
                    .ok_or("publication revision")?,
                previous
                    .source
                    .source_revision
                    .checked_add(1)
                    .ok_or("source revision")?,
            )
        }
        None => (
            AdmissionPublicationPreconditionV1::Bootstrap {
                restored_publication_high_water: Some(0),
            },
            1,
            1,
        ),
    };
    let change = AdmissionAuthorityPublicationChangeV1 {
        key,
        source: AdmissionPublicationSourceV1 {
            authority: "game-runtime-publisher".into(),
            purpose: AdmissionPublicationPurposeV1::RuntimeOwnershipAndReadiness,
            source_revision,
            decision_identity: format!("bestiary-runtime-ready-{publication_revision}"),
            source_observed_at: now,
            clock_uncertainty_seconds: 0,
        },
        precondition,
        publication_revision,
        state: AdmissionAuthorityGuardStateV1::Runtime {
            ownership_generation,
            ready: true,
            route_revision: "route-1".into(),
            runtime_observation_revision: "runtime-1".into(),
            protocol_major: 1,
            transport_profile: 1,
            ruleset_revision: "ruleset-1".into(),
            content_revision: "content-1".into(),
            map_revision: "map-1".into(),
            world_policy_revision: WORLD_POLICY_REVISION.into(),
            offer_revision: "offer-1".into(),
        },
    };
    let publication = ground_native_readiness_enforcement::prepare(change, now)?;
    let disposition = replay_setup(
        root,
        "runtime readiness",
        assignment_transient,
        async || root.publish_runtime_readiness(node, &publication).await,
    )
    .await?;
    // Existing proves the identical publication already committed before its reply was lost.
    if !matches!(
        disposition,
        GuardPublicationDisposition::Applied | GuardPublicationDisposition::Existing
    ) {
        return Err(format!("unexpected readiness outcome: {disposition:?}").into());
    }
    Ok(())
}

async fn seed_character(
    pool: &sqlx::PgPool,
    initialized: bool,
    seed_session: bool,
    birth_vocation: Option<&str>,
) -> TestResult {
    sqlx::query(
        "INSERT INTO game_character_interpretations VALUES \
         (1,'profile-1','ruleset-1','content-1','starter-1',1)",
    )
    .execute(pool)
    .await?;
    sqlx::query("INSERT INTO game_character_account_guards VALUES (encode($1,'hex')::uuid)")
        .bind(id(40).as_slice())
        .execute(pool)
        .await?;
    sqlx::query(
        "INSERT INTO game_character_roots(character_id, account_id, world_id, lifecycle, character_revision, profile_revision, ruleset_revision, content_revision, starter_template_revision, name, sex, creation_vocation) VALUES \
         (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,\
          1,1,'profile-1','ruleset-1','content-1','starter-1','Fixture Hero',2,$4)",
    )
    .bind(id(CHARACTER).as_slice())
    .bind(id(40).as_slice())
    .bind(id(WORLD).as_slice())
    .bind(birth_vocation.map(str::to_ascii_lowercase))
    .execute(pool)
    .await?;
    let binding = bootstrap_binding(birth_vocation);
    sqlx::query(
        "INSERT INTO game_character_operation_receipts(\
           operation_id,command_binding,account_id,character_id,world_id,character_revision,\
           event_id,occurred_at,server_build_id,transaction_id,issuer_decision_id,\
           intent_source_revision,issued_at_source,expires_at_source) \
         VALUES (encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid,encode($4,'hex')::uuid,\
           encode($5,'hex')::uuid,1,encode($6,'hex')::uuid,1,'test/1',\
           encode($7,'hex')::uuid,encode($8,'hex')::uuid,1,1,120)",
    )
    .bind(id(30).as_slice())
    .bind(&binding)
    .bind(id(40).as_slice())
    .bind(id(CHARACTER).as_slice())
    .bind(id(WORLD).as_slice())
    .bind(id(32).as_slice())
    .bind(id(33).as_slice())
    .bind(id(31).as_slice())
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO game_character_bootstrap_intent_floors VALUES \
         (1,1,encode($1,'hex')::uuid,$2)",
    )
    .bind(id(31).as_slice())
    .bind(&binding)
    .execute(pool)
    .await?;
    if initialized {
        sqlx::query(
            "INSERT INTO game_character_progression_state VALUES \
             (encode($1,'hex')::uuid,1,50,1000,'profile-1','ruleset-1','content-1',\
              'simulation-1','evidence-1','declaration-1','policy-1','reward-1')",
        )
        .bind(id(CHARACTER).as_slice())
        .execute(pool)
        .await?;
    }
    if !seed_session {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO game_durability_reconnect_sessions(\
           game_session_id,account_id,character_id,world_id,runtime_scope_kind,\
           runtime_scope_world_id,runtime_scope_channel_id,control_loss_epoch,\
           original_grace_deadline,predecessor_generation,character_lease_generation,\
           scope_ownership_generation,current_generation,current_transport_ref,session_state) \
         VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,\
           encode($4,'hex')::uuid,1,encode($4,'hex')::uuid,encode($5,'hex')::uuid,\
           1,999999,1,1,1,1,$6,1)",
    )
    .bind(id(SESSION).as_slice())
    .bind(id(40).as_slice())
    .bind(id(CHARACTER).as_slice())
    .bind(id(WORLD).as_slice())
    .bind(id(CHANNEL).as_slice())
    .bind([9_u8; 16].as_slice())
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO game_durability_admission_account_guards VALUES \
         (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,\
          1,'test',1,'account-current',1,0,'{}')",
    )
    .bind(id(40).as_slice())
    .bind(id(CHARACTER).as_slice())
    .bind(id(SESSION).as_slice())
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO game_durability_admission_character_guards VALUES \
         (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,\
          true,1,encode($4,'hex')::uuid,1,'test',1,'character-current',1,0,'{}')",
    )
    .bind(id(CHARACTER).as_slice())
    .bind(id(40).as_slice())
    .bind(id(WORLD).as_slice())
    .bind(id(SESSION).as_slice())
    .execute(pool)
    .await?;
    Ok(())
}

pub(crate) fn context() -> ProgressionRevisionContext<String> {
    ProgressionRevisionContext {
        profile: "profile-1".into(),
        ruleset: "ruleset-1".into(),
        content: "content-1".into(),
        simulation: "simulation-1".into(),
        evidence: "evidence-1".into(),
        declaration: "declaration-1".into(),
    }
}

pub(crate) fn item_fence() -> TestResult<crate::durability::item_transfer::CurrentCharacterItemFence>
{
    Ok(
        crate::durability::item_transfer::CurrentCharacterItemFence {
            character_id: CharacterId::from_bytes(id(CHARACTER)).map_err(debug)?,
            game_session_id: crate::foundation::GameSessionId::decode(&id(SESSION))
                .map_err(debug)?,
            connection_generation: ConnectionGeneration::new(1).map_err(debug)?,
            character_lease_generation: 1,
            runtime_scope: scope()?,
            scope_ownership_generation: ScopeOwnershipGeneration::new(1).map_err(debug)?,
        },
    )
}

pub(crate) fn fence(revision: u64) -> TestResult<CurrentCharacterGameplayFence> {
    Ok(CurrentCharacterGameplayFence {
        character_id: CharacterId::from_bytes(id(CHARACTER)).map_err(debug)?,
        game_session_id: crate::foundation::GameSessionId::decode(&id(SESSION)).map_err(debug)?,
        connection_generation: ConnectionGeneration::new(1).map_err(debug)?,
        character_lease_generation: 1,
        runtime_scope: scope()?,
        scope_ownership_generation: ScopeOwnershipGeneration::new(1).map_err(debug)?,
        expected_character_revision: CharacterRevision::new(revision).map_err(debug)?,
    })
}
