//! IP bans v2: the durable projection and its freshness proof at every real admission owner.
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::RecoverySource;
use super::preadmission_fixtures::{FrozenAdmissionClock, race_grant};
use super::{Dependencies, TestResult, maintain_ready, prepare_current_session};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::platform_streams::enforcement_wire::{
    Code, EnforcementResult, Intent, RuntimeEffect, State, StreamState,
};
use crate::durability::platform_streams::ip_ban::{Action, Page, Reply};
use crate::durability::platform_streams::ip_ban_wire::{
    Checkpoint, ConnectionSource, IpBanCommand, SourceAddress, StreamPosition, parse_result,
};
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
};
use crate::foundation::{
    AuthenticatedTransportRefV1, CharacterId, GameSessionId, GameSessionState,
};
use crate::gameplay_transport::composed_admission::{
    FRESH_COMMIT_START_BARRIER, FreshCommitStartBarrier,
};
use crate::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, ConnectionEnd, ConnectionIdentifiers, ControlLossResult,
    FreshAdmissionAuthority, ResumeAttempt, admit_frame,
};
use crate::gameplay_transport::connection_source::accepted_from;
use crate::gameplay_transport::{ComposedFreshAdmission, canonical_uuid};
use std::net::SocketAddr;
use std::sync::Arc;

const START: i64 = 1_700_000_000_000;
const END: i64 = 1_700_003_600_000;
/// The bound between the two clocks that the configuration row of these tests names.
const DRIFT: i64 = 1_000;
const BANNED: &str = "198.51.100.7";
const CLEAN: &str = "198.51.100.8";

type Authority<'a, 'b> = ReconciledCharacterAuthority<'a, 'b>;

#[test]
fn ip_ban_projection_admits_only_on_a_fresh_complete_proof() -> TestResult {
    scenario("ip_ban_projection", Case::Projection)
}

#[test]
fn ip_ban_refuses_bootstrap_and_a_ban_that_lands_before_the_commit() -> TestResult {
    scenario("ip_ban_bootstrap", Case::Bootstrap)
}

#[test]
fn ip_ban_refuses_resume_without_ending_the_session() -> TestResult {
    scenario("ip_ban_resume", Case::Resume)
}

#[derive(Clone, Copy)]
enum Case {
    Projection,
    Bootstrap,
    Resume,
}

fn scenario(tag: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .name(tag.into())
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move |admin| {
                let h = Harness::create_with_admission_seed(admin, tag, true, false).await?;
                let result = match case {
                    Case::Projection => projection(&h).await,
                    Case::Bootstrap => bootstrap(&h).await,
                    Case::Resume => resume(&h).await,
                };
                let cleanup = h.cleanup().await;
                result?;
                cleanup
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "ip ban test thread failed")?
        .map_err(Into::into)
}

fn uuid(n: u16) -> String {
    format!("019a0000-0000-7000-8000-{n:012}")
}

async fn clock(h: &Harness, now_ms: i64) -> TestResult {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE OR REPLACE FUNCTION game_platform_enforcement_now_ms() RETURNS BIGINT
         LANGUAGE sql SET search_path=pg_catalog,public AS $$ SELECT {now_ms}::bigint $$"
    )))
    .execute(&h.pool)
    .await?;
    Ok(())
}

async fn enable(h: &Harness) -> TestResult {
    sqlx::query(
        "UPDATE game_platform_ip_ban_configuration
         SET enabled=true,supported_policy_revision=1,clock_uncertainty_ms=$1",
    )
    .bind(DRIFT)
    .execute(&h.pool)
    .await?;
    Ok(())
}

/// A synthetic `APPLY`; Platform's own evidence replaces this shape when it is delivered.
fn apply(operation: u16, stream: u16, address: &str) -> TestResult<IpBanCommand> {
    let mut command = IpBanCommand::parse(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../docs/contracts/fixtures/game-ip-ban-wire-v2/command-apply.json"
    )))
    .ok_or("command fixture")?;
    command.operation_id = uuid(operation);
    command.sanction_stream_id = uuid(stream);
    command.source_address = SourceAddress::parse(address).ok_or("address")?;
    Ok(command)
}

fn follow_up(base: &IpBanCommand, operation: u16, intent: Intent, revision: i64) -> IpBanCommand {
    let mut command = base.clone();
    command.operation_id = uuid(operation);
    command.intent = intent;
    command.decision_revision = revision;
    command.prior_decision_revision = (intent != Intent::Expire).then_some(base.decision_revision);
    if intent != Intent::Replace {
        command.effective_at_ms = None;
        command.expires_at_ms = None;
    }
    if intent == Intent::Expire {
        command.reason_code = None;
    }
    command
}

async fn act(h: &Harness, authority: &Authority<'_, '_>, action: Action) -> TestResult<Reply> {
    maintain_ready(&h.root).await?;
    h.root
        .platform_ip_ban(authority, &h.node, action)
        .await
        .map_err(debug)
}

async fn decide(
    h: &Harness,
    authority: &Authority<'_, '_>,
    command: &IpBanCommand,
) -> TestResult<EnforcementResult> {
    let raw = command.encode().ok_or("encode")?;
    let Reply::Result(Some(bytes)) = act(h, authority, Action::Decide(raw)).await? else {
        return Err("a decision has a result".into());
    };
    parse_result(&bytes).ok_or_else(|| "result codec".into())
}

/// Serve one page boundary: the journal moves from `after` to `next`, complete up to `through`.
async fn advance(
    h: &Harness,
    authority: &Authority<'_, '_>,
    (after, next): (i64, Option<i64>),
    items: usize,
    (epoch, through, complete_ms): (i64, i64, i64),
) -> TestResult<Option<&'static str>> {
    let cursor = |position: i64| StreamPosition { epoch, position }.cursor();
    let action = Action::Advance(Page {
        after: (after > 0).then(|| cursor(after)),
        items,
        next: next.map(cursor),
        checkpoint: Checkpoint {
            stream_epoch: epoch,
            through_position: through,
            complete_through_ms: complete_ms,
        },
    });
    match act(h, authority, action).await? {
        Reply::Done | Reply::Moved => Ok(None),
        Reply::Unproven(reason) => Ok(Some(reason)),
        _ => Err("page reply".into()),
    }
}

async fn admitted(h: &Harness, address: Option<&str>) -> TestResult<bool> {
    maintain_ready(&h.root).await?;
    let source = match address {
        Some(address) => Some(SourceAddress::parse(address).ok_or("address")?),
        None => None,
    };
    h.root
        .connection_source_admitted(ConnectionSource::Checked(source))
        .await
        .map_err(debug)
}

async fn projection(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let now = START + 500_000;
    clock(h, now).await?;
    let first = apply(701, 801, BANNED)?;

    // The configuration row decides, not the caller.
    maintain_ready(&h.root).await?;
    assert!(
        h.root
            .platform_ip_ban(
                &authority,
                &h.node,
                Action::Decide(first.encode().ok_or("encode")?)
            )
            .await
            .is_err()
    );
    assert!(!admitted(h, Some(CLEAN)).await?, "profile off, node on");
    enable(h).await?;
    assert!(!admitted(h, Some(CLEAN)).await?, "no checkpoint yet");

    let applied = decide(h, &authority, &first).await?;
    assert_eq!(
        (
            applied.state,
            applied.result_code,
            applied.stream_state,
            applied.runtime_effect
        ),
        (
            State::Applied,
            Code::Ok,
            StreamState::Active,
            RuntimeEffect::OnNextAdmission
        )
    );
    assert!(
        !admitted(h, Some(CLEAN)).await?,
        "decided commands are no proof before their page is complete"
    );
    assert_eq!(
        advance(h, &authority, (0, Some(4)), 1, (3, 4, now)).await?,
        None
    );
    assert!(!admitted(h, Some(BANNED)).await?);
    assert!(admitted(h, Some(CLEAN)).await?);
    assert!(!admitted(h, None).await?, "no trusted peer");

    // The proof lasts 30 seconds of the worst clock. A new empty page renews it.
    clock(h, now + 30_000 - DRIFT).await?;
    assert!(admitted(h, Some(CLEAN)).await?);
    clock(h, now + 30_001 - DRIFT).await?;
    assert!(!admitted(h, Some(CLEAN)).await?);
    let later = now + 40_000;
    clock(h, later).await?;
    assert_eq!(
        advance(h, &authority, (4, None), 0, (3, 4, later)).await?,
        None
    );
    assert!(admitted(h, Some(CLEAN)).await?);
    clock(h, later - DRIFT - 1).await?;
    assert!(
        !admitted(h, Some(CLEAN)).await?,
        "a proof from the future of this clock proves nothing"
    );
    clock(h, later).await?;

    // The same command answers the same bytes; other bytes under it change nothing.
    assert_eq!(decide(h, &authority, &first).await?, applied);
    let mut conflict = first.clone();
    conflict.source_address = SourceAddress::parse(CLEAN).ok_or("address")?;
    assert_eq!(decide(h, &authority, &conflict).await?, applied);
    assert!(admitted(h, Some(CLEAN)).await?);
    let conflicts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_platform_ip_ban_conflicts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(conflicts, 1);

    // Two lineages may ban one address: revoking the first leaves the second in force.
    let second = apply(702, 802, BANNED)?;
    assert_eq!(decide(h, &authority, &second).await?.state, State::Applied);
    let revoke = follow_up(&first, 703, Intent::Revoke, 2);
    assert_eq!(decide(h, &authority, &revoke).await?.state, State::Revoked);
    assert_eq!(
        advance(h, &authority, (4, Some(6)), 2, (3, 6, later)).await?,
        None
    );
    assert!(!admitted(h, Some(BANNED)).await?);

    // An expiry waits for the certain end. The ban itself ends at the same moment.
    let expire = follow_up(&second, 704, Intent::Expire, 1);
    let waiting = decide(h, &authority, &expire).await?;
    assert_eq!(
        (waiting.state, waiting.result_code),
        (State::AcceptedPending, Code::PendingExpiry)
    );
    for (at, open) in [(END + DRIFT - 1, false), (END + DRIFT, true)] {
        clock(h, at).await?;
        assert_eq!(
            advance(h, &authority, (6, None), 0, (3, 6, at)).await?,
            None
        );
        assert_eq!(admitted(h, Some(BANNED)).await?, open);
    }
    let Reply::Commands(due) = act(h, &authority, Action::Due).await? else {
        return Err("due reply".into());
    };
    assert_eq!(due, [expire.encode().ok_or("encode")?]);
    let expired = decide(h, &authority, &expire).await?;
    assert_eq!(
        (expired.state, expired.receipt_revision),
        (State::Expired, 2)
    );

    // Every decided revision is published once, in order.
    let mut published = Vec::new();
    loop {
        let Reply::Publication(next) = act(h, &authority, Action::Next).await? else {
            return Err("publication reply".into());
        };
        let Some((position, result)) = next else {
            break;
        };
        published.push((result.operation, result.revision));
        act(
            h,
            &authority,
            Action::Delivered {
                position,
                accepted: true,
            },
        )
        .await?;
    }
    assert_eq!(
        published,
        [(701, 1), (702, 1), (703, 1), (704, 1), (704, 2)].map(|(n, revision)| (uuid(n), revision))
    );

    // A journal that shrank or changed its epoch withdraws the proof it contradicts.
    let ended = END + DRIFT;
    for (epoch, through, reason) in [(3, 5, "ip_ban_gap"), (4, 6, "ip_ban_epoch")] {
        assert!(admitted(h, Some(CLEAN)).await?);
        let after = Some(
            StreamPosition {
                epoch: 3,
                position: 6,
            }
            .cursor(),
        );
        // The node asks this before it decides the first command of the page.
        let page = Page {
            after,
            items: 0,
            next: None,
            checkpoint: Checkpoint {
                stream_epoch: epoch,
                through_position: through,
                complete_through_ms: ended,
            },
        };
        let reply = act(h, &authority, Action::Examine(page)).await?;
        assert!(matches!(reply, Reply::Unproven(actual) if actual == reason));
        assert!(!admitted(h, Some(CLEAN)).await?);
        assert_eq!(
            advance(h, &authority, (6, None), 0, (3, 6, ended)).await?,
            None
        );
    }
    let error =
        sqlx::query("UPDATE game_platform_ip_ban_receipts SET command_bytes=decode('01','hex')")
            .execute(&h.pool)
            .await
            .err()
            .ok_or("binding mutation succeeded")?;
    assert!(matches!(error, sqlx::Error::Database(ref e) if e.code().as_deref() == Some("23514")));
    Ok(())
}

struct Identifiers;

impl ConnectionIdentifiers for Identifiers {
    fn game_session_id(&self) -> Option<GameSessionId> {
        GameSessionId::decode(&id(91)).ok()
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        AuthenticatedTransportRefV1::decode(&[91; 16]).ok()
    }
}

fn peer(address: &str) -> TestResult<SocketAddr> {
    Ok(SocketAddr::new(address.parse()?, 50_000))
}

fn refused<T>(result: &Result<T, ConnectionEnd>) -> bool {
    matches!(
        result,
        Err(ConnectionEnd::AdmissionRefused(AdmissionRefusal::Rejected))
    )
}

/// A frozen node clock and a proven empty journal at the same moment.
async fn proven(h: &Harness, authority: &Authority<'_, '_>, now: u64) -> TestResult<i64> {
    let now_ms = i64::try_from(now)? * 1_000;
    clock(h, now_ms).await?;
    enable(h).await?;
    assert_eq!(
        advance(h, authority, (0, None), 0, (3, 0, now_ms)).await?,
        None
    );
    Ok(now_ms)
}

/// Ban the address directly in the projection, as another node's decision would appear.
async fn ban(h: &Harness, stream: u16, address: &str, now_ms: i64) -> TestResult {
    sqlx::query(
        "INSERT INTO game_platform_ip_ban_streams(sanction_stream_id,decision_revision,source_address,state,effective_at_ms,expires_at_ms,reason_code,policy_revision)
         VALUES($1::uuid,1,$2,'ACTIVE',$3,$4,7,1)",
    )
    .bind(uuid(stream))
    .bind(address)
    .bind(now_ms - 10_000)
    .bind(now_ms + 3_600_000)
    .execute(&h.pool)
    .await?;
    Ok(())
}

async fn receipts(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_durability_fresh_admission_receipts")
            .fetch_one(&h.pool)
            .await?,
    )
}

async fn login(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    token: &str,
) -> TestResult<Result<AdmittedSession, ConnectionEnd>> {
    maintain_ready(owner.root).await?;
    let frame = oteryn_protocol_oteryn::encode_client_bootstrap(
        &oteryn_protocol_oteryn::ClientBootstrapValue {
            schema_revision: 1,
            character_id: CharacterId::decode(&id(41)).map_err(debug)?,
            admission_material: token.as_bytes(),
            client_build_id: "ip-ban-test",
            supported_capabilities: &[],
        },
    )
    .map_err(debug)?;
    // Wide enough for every frame of the entry, so an unread client never blocks it.
    let (mut server, _client) = tokio::io::duplex(1 << 20);
    Ok(admit_frame(&mut server, &frame, owner, &Identifiers).await)
}

async fn bootstrap(h: &Harness) -> TestResult {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let now_s = i64::try_from(now)?;
    let _clock = FrozenAdmissionClock::install(h, now_s).await?;
    let source = RecoverySource::start_at(h, Some(now)).await?;
    let mut runtime = super::fresh_fixture::fresh::Source::new(now_s)?;
    runtime
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    let publication = AdmissionAuthorityPublicationV1::prepare(&runtime, now_s).map_err(debug)?;
    h.root
        .publish_runtime_readiness(&h.node, &publication)
        .await
        .map_err(debug)?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    source
        .evidence
        .refresh_account(&h.root, &h.node, &canonical_uuid(&id(40)))
        .await
        .map_err(debug)?;
    let now_ms = proven(h, &authority, now).await?;
    ban(h, 801, BANNED, now_ms).await?;
    let deps = Dependencies::new()?;
    let mut owner = deps.owner(h, &authority);
    owner.evidence = &source.evidence;
    Arc::get_mut(&mut owner.states)
        .ok_or("exclusive states")?
        .ip_ban_enabled = true;
    let token = race_grant(now)?;

    assert!(refused(&login(&owner, &token).await?), "no trusted peer");
    let banned = Box::pin(accepted_from(peer(BANNED)?, login(&owner, &token))).await?;
    assert!(refused(&banned), "banned address");
    assert_eq!(receipts(h).await?, 0);

    // The early answer was yes. The ban lands before the commit, which decides again.
    let barrier = Arc::new(FreshCommitStartBarrier::default());
    let entry = FRESH_COMMIT_START_BARRIER.scope(
        Arc::clone(&barrier),
        accepted_from(peer(CLEAN)?, login(&owner, &token)),
    );
    let landing = async {
        barrier.ready.notified().await;
        let landed = ban(h, 802, CLEAN, now_ms).await;
        barrier.proceed.notify_one();
        landed
    };
    let (raced, landed) = Box::pin(async { tokio::join!(entry, landing) }).await;
    landed?;
    assert!(raced?.is_err(), "the commit admitted a banned address");
    assert_eq!(receipts(h).await?, 0);

    // The very same grant enters once the ban is gone, so nothing else refused it.
    sqlx::query("UPDATE game_platform_ip_ban_streams SET state='REVOKED' WHERE source_address=$1")
        .bind(CLEAN)
        .execute(&h.pool)
        .await?;
    Box::pin(accepted_from(peer(CLEAN)?, login(&owner, &token)))
        .await?
        .map_err(debug)?;
    assert_eq!(receipts(h).await?, 1);
    Ok(())
}

async fn resume(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let _clock = FrozenAdmissionClock::install(h, now).await?;
    let source = RecoverySource::start_at(h, Some(u64::try_from(now)?)).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let now_ms = proven(h, &authority, u64::try_from(now)?).await?;
    ban(h, 801, BANNED, now_ms).await?;
    let deps = Dependencies::new()?;
    let mut owner = deps.owner(h, &authority);
    owner.evidence = &source.evidence;
    Arc::get_mut(&mut owner.states)
        .ok_or("exclusive states")?
        .ip_ban_enabled = true;
    let session = deps.admitted.game_session_id;
    // Native connection entry owns this command ledger; the fixture admitted durably above.
    owner.states.command_ingress.admit(session);
    assert_eq!(
        owner
            .lose_control(deps.admitted, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let credential = recovery_token(now, 98)?;
    let attempt = || -> TestResult<ResumeAttempt<'_>> {
        Ok(ResumeAttempt {
            game_session_id: session,
            recovery_material: credential.as_bytes(),
            last_applied_server_sequence: 0,
            transport: AuthenticatedTransportRefV1::decode(&[98; 16]).map_err(debug)?,
            supported_capabilities: &[],
        })
    };
    let state = async || -> TestResult<GameSessionState> {
        Ok(FreshAdmissionStore::from_root(h.root.clone())
            .current_session(session)
            .await?
            .session_state())
    };
    assert!(
        matches!(
            owner.resume(attempt()?).await,
            Err(AdmissionRefusal::Rejected)
        ),
        "no trusted peer"
    );
    assert!(
        matches!(
            accepted_from(peer(BANNED)?, owner.resume(attempt()?)).await,
            Err(AdmissionRefusal::Rejected)
        ),
        "banned address"
    );
    assert_eq!(
        state().await?,
        GameSessionState::Reconnectable,
        "a refused address ends nothing; another connection may still resume"
    );
    let resumed = accepted_from(peer(CLEAN)?, owner.resume(attempt()?))
        .await
        .map_err(|error| format!("clean address: {error:?}"))?;
    assert_eq!(resumed.game_session_id, session);
    assert_eq!(state().await?, GameSessionState::Active);
    // A ban that arrives now does not end the running session.
    ban(h, 802, CLEAN, now_ms).await?;
    assert!(owner.staff_refresh(resumed).await);
    assert_eq!(state().await?, GameSessionState::Active);
    Ok(())
}

/// The fixture issuer's recovery credential, issued at the frozen moment.
fn recovery_token(now: i64, nonce: u8) -> TestResult<String> {
    use base64::Engine as _;
    use ed25519_dalek::Signer as _;
    let token = RecoverySource::token(nonce)?;
    let mut parts = token.split('.');
    let header = parts.next().ok_or("header")?;
    let payload = parts.next().ok_or("payload")?;
    let codec = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let mut claims: serde_json::Value = serde_json::from_slice(&codec.decode(payload)?)?;
    claims["iat"] = now.into();
    claims["nbf"] = now.into();
    claims["exp"] = (now + 30).into();
    let input = format!("{header}.{}", codec.encode(serde_json::to_vec(&claims)?));
    let signature = ed25519_dalek::SigningKey::from_bytes(&[23; 32]).sign(input.as_bytes());
    Ok(format!("{input}.{}", codec.encode(signature.to_bytes())))
}
