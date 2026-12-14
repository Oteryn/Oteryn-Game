//! C4 command conformance: generated command sequences through the real dispatch
//! (`serve_admitted` over the composed owner) against PostgreSQL, with two real characters
//! admitted in one Channel by the player-trade fixture.
//!
//! After every step it checks, for every registered command id:
//! - the session stays connected unless the input was a protocol violation (`disconnect`);
//! - nothing panics (`panic`);
//! - a replayed `CommandId` returns the original outcome and applies nothing (`replay`);
//! - a step never raises the carried weight above the capacity (`capacity`);
//! - no balance column holds a negative value (`balance`);
//! - no durable holder is left checked out (`holder`);
//! - the other player's durable rows are unchanged (`other_player`).
//!
//! Known violations owned by other lanes are listed in `tests/command_conformance_allowlist.tsv`;
//! an entry that no longer occurs fails the run, so the list only shrinks.

#[path = "command_conformance_fixtures/generator.rs"]
pub(super) mod generator;

use super::TestResult;
use crate::bestiary_postgres_harness::{Harness, debug};
use crate::durability::DurabilityRoot;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{
        AdmittedSession, ConnectionEnd, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
    },
    tcp_tls::{read_frame, write_frame},
};
use generator::{InputClass, Rng, Step, World};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_wire_envelope,
    encode_client_command, inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1,
    world_spatial_entities::EntityRef,
};
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Mutex;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

/// The fixed CI seed and size: a bounded run per profile within the 120 s budget.
const CI_SEED: u64 = 0xC4C0_FFEE_0000_0001;
const CI_STEPS: usize = 96;
/// A step that produces no result within this bound has a stuck holder or a hung route.
const STEP_DEADLINE: Duration = Duration::from_secs(30);
/// Background owners may hold the root briefly after a reply; longer is a stuck holder.
const HOLDER_DEADLINE: Duration = Duration::from_secs(5);
const ALLOWLIST: &str = include_str!("../../../../tests/command_conformance_allowlist.tsv");

/// The acting character's fixture profile; the other character is an ordinary peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Profile {
    /// No vocation (the durable default), a bank balance and room to carry.
    NoVocation,
    /// Carried weight equals the capacity: any added weight is over.
    FullCapacity,
    /// No bank balance and no coins.
    ZeroBalance,
}

impl Profile {
    const fn name(self) -> &'static str {
        match self {
            Self::NoVocation => "no_vocation",
            Self::FullCapacity => "full_capacity",
            Self::ZeroBalance => "zero_balance",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        [Self::NoVocation, Self::FullCapacity, Self::ZeroBalance]
            .into_iter()
            .find(|profile| profile.name() == name)
    }
}

/// One invariant broken by one step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Violation {
    pub(super) invariant: &'static str,
    pub(super) command: u32,
    pub(super) class: InputClass,
    pub(super) step: usize,
    pub(super) detail: String,
}

impl Violation {
    fn key(&self) -> (String, u32, InputClass) {
        (self.invariant.to_owned(), self.command, self.class)
    }
}

enum Plan {
    Explore { seed: u64, steps: usize },
    Replay(Vec<Step>),
}

struct Outcome {
    steps: Vec<Step>,
    violations: Vec<Violation>,
}

/// `run_client` takes a plain function: the plan and outcome travel through these slots,
/// and `SERIAL` keeps concurrent profile tests from sharing them.
static SERIAL: Mutex<()> = Mutex::new(());
static PLAN: Mutex<Option<(Profile, Plan)>> = Mutex::new(None);
static OUTCOME: Mutex<Option<Result<Outcome, String>>> = Mutex::new(None);

fn env_number<T: std::str::FromStr>(name: &str, default: T) -> TestResult<T> {
    match std::env::var(name) {
        Err(std::env::VarError::NotPresent) => Ok(default),
        Err(error) => Err(format!("{name}: {error}").into()),
        Ok(value) => value
            .parse()
            .map_err(|_| format!("{name}={value:?} is not a number").into()),
    }
}

fn one_run(profile: Profile, plan: Plan) -> TestResult<Outcome> {
    *PLAN.lock().map_err(debug)? = Some((profile, plan));
    *OUTCOME.lock().map_err(debug)? = None;
    super::player_trade_fixtures::run_client(drive)?;
    OUTCOME
        .lock()
        .map_err(debug)?
        .take()
        .ok_or("the conformance driver did not run")?
        .map_err(Into::into)
}

/// The PostgreSQL case for one profile. Route-less lanes return at once; a malformed admin URL
/// is an error.
pub(super) fn run(profile: Profile) -> TestResult {
    match std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") {
        Err(std::env::VarError::NotPresent) => return Ok(()),
        Err(error) => return Err(format!("OTERYN_TEST_POSTGRES_ADMIN_URL: {error}").into()),
        Ok(_) => {}
    }
    let _serial = SERIAL.lock().map_err(debug)?;
    let seed = env_number("OTERYN_CONFORMANCE_SEED", CI_SEED)?;
    let steps = env_number("OTERYN_CONFORMANCE_STEPS", CI_STEPS)?;
    let shrink_attempts = env_number("OTERYN_CONFORMANCE_SHRINK_ATTEMPTS", 6_usize)?;
    let started = std::time::Instant::now();
    let outcome = one_run(profile, Plan::Explore { seed, steps })?;
    let allowlist = Allowlist::parse(ALLOWLIST)?;
    let mut seen = BTreeMap::new();
    for violation in &outcome.violations {
        seen.entry(violation.key())
            .or_insert_with(|| violation.clone());
    }
    let mut unexpected = Vec::new();
    for violation in seen.values() {
        if !allowlist.covers(profile, violation) {
            unexpected.push(violation.clone());
        }
    }
    let mut report = String::new();
    for violation in &unexpected {
        let prefix = outcome.steps[..=violation.step].to_vec();
        let key = violation.key();
        let minimal = minimise(profile, prefix, shrink_attempts, &key)?;
        report.push_str(&format!(
            "\n{}\t{}\t{}\t{}\t{}\t{}",
            violation.invariant,
            violation.command,
            violation.class.name(),
            profile.name(),
            violation.detail,
            minimal
                .iter()
                .map(Step::encode)
                .collect::<Vec<_>>()
                .join(" "),
        ));
    }
    // Only the CI seed and size can prove an allowlisted entry stale.
    let stale: Vec<_> = if seed == CI_SEED && steps == CI_STEPS {
        allowlist
            .entries
            .iter()
            .filter(|entry| entry.profile.is_none_or(|p| p == profile))
            .filter(|entry| {
                !seen
                    .keys()
                    .any(|key| *key == (entry.invariant.clone(), entry.command, entry.class))
            })
            .map(|entry| entry.finding.clone())
            .collect()
    } else {
        Vec::new()
    };
    eprintln!(
        "COMMAND_CONFORMANCE profile={} seed={seed:#x} steps={} violations={} unexpected={} \
         stale={} elapsed_ms={}",
        profile.name(),
        outcome.steps.len(),
        seen.len(),
        unexpected.len(),
        stale.len(),
        started.elapsed().as_millis(),
    );
    if !unexpected.is_empty() {
        return Err(format!(
            "command conformance violations (invariant, command, class, profile, detail, \
             minimised steps):{report}"
        )
        .into());
    }
    if !stale.is_empty() {
        return Err(format!(
            "allowlisted findings no longer occur; remove them from \
             tests/command_conformance_allowlist.tsv: {stale:?}"
        )
        .into());
    }
    Ok(())
}

/// The shortest step sequence found, within `attempts` fresh runs, that still breaks `key`.
fn minimise(
    profile: Profile,
    prefix: Vec<Step>,
    attempts: usize,
    key: &(String, u32, InputClass),
) -> TestResult<Vec<Step>> {
    let reproduces = |steps: &[Step]| -> bool {
        one_run(profile, Plan::Replay(steps.to_vec()))
            .is_ok_and(|outcome| outcome.violations.iter().any(|v| v.key() == *key))
    };
    let last = prefix.last().cloned().ok_or("empty failing prefix")?;
    if attempts == 0 {
        return Ok(prefix);
    }
    // Most violations need only their own step.
    if last.replay_of.is_none() && reproduces(std::slice::from_ref(&last)) {
        return Ok(vec![last]);
    }
    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    Ok(runtime.block_on(generator::shrink(
        prefix,
        attempts - 1,
        async |steps: &[Step]| reproduces(steps),
    )))
}

pub(super) struct AllowEntry {
    pub(super) finding: String,
    pub(super) invariant: String,
    pub(super) command: u32,
    pub(super) class: InputClass,
    pub(super) profile: Option<Profile>,
    pub(super) location: String,
    pub(super) lane: String,
}

pub(super) struct Allowlist {
    pub(super) entries: Vec<AllowEntry>,
}

/// The lanes that own findings this lane may only allowlist.
pub(super) const OWNING_LANES: [&str; 11] = [
    "T1", "T2", "T3", "T4", "T5a", "T5b", "T6", "T7", "T8", "T9", "C4",
];
pub(super) const INVARIANTS: [&str; 7] = [
    "disconnect",
    "panic",
    "replay",
    "capacity",
    "balance",
    "holder",
    "other_player",
];

impl Allowlist {
    /// `finding, invariant, command, class, profile|*, file:line, lane, minimised steps`.
    pub(super) fn parse(text: &str) -> Result<Self, String> {
        let mut entries = Vec::new();
        let mut keys = BTreeSet::new();
        for line in text
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty())
        {
            let fields: Vec<_> = line.split('\t').collect();
            let [
                finding,
                invariant,
                command,
                class,
                profile,
                location,
                lane,
                repro,
            ] = fields[..]
            else {
                return Err(format!("allowlist row needs 8 fields: {line}"));
            };
            if !INVARIANTS.contains(&invariant) {
                return Err(format!("unknown invariant {invariant}: {line}"));
            }
            if !OWNING_LANES.contains(&lane) {
                return Err(format!("unknown owning lane {lane}: {line}"));
            }
            let (file, number) = location
                .rsplit_once(':')
                .ok_or_else(|| format!("location must be file:line: {line}"))?;
            if file.is_empty() || number.parse::<u32>().is_err() {
                return Err(format!("location must be file:line: {line}"));
            }
            let class =
                InputClass::parse(class).ok_or_else(|| format!("unknown class {class}: {line}"))?;
            let profile = match profile {
                "*" => None,
                name => {
                    Some(Profile::parse(name).ok_or_else(|| format!("unknown profile: {line}"))?)
                }
            };
            let mut earlier = Vec::new();
            for step in repro.split(' ') {
                let step = Step::decode(step, &earlier)?;
                earlier.push(step);
            }
            if earlier.is_empty() {
                return Err(format!("allowlist row needs a reproduction: {line}"));
            }
            let command: u32 = command
                .parse()
                .map_err(|_| format!("bad command id: {line}"))?;
            if !keys.insert((invariant, command, class, profile.map(Profile::name))) {
                return Err(format!("duplicate allowlist key: {line}"));
            }
            entries.push(AllowEntry {
                finding: finding.to_owned(),
                invariant: invariant.to_owned(),
                command,
                class,
                profile,
                location: location.to_owned(),
                lane: lane.to_owned(),
            });
        }
        Ok(Self { entries })
    }

    fn covers(&self, profile: Profile, violation: &Violation) -> bool {
        self.entries.iter().any(|entry| {
            entry.profile.is_none_or(|p| p == profile)
                && entry.invariant == violation.invariant
                && entry.command == violation.command
                && entry.class == violation.class
        })
    }
}

/// Polls a boxed future inside `catch_unwind`, so a panicking route becomes a violation.
struct CatchUnwind<F>(Pin<Box<F>>);

impl<F: Future> Future for CatchUnwind<F> {
    type Output = Result<F::Output, String>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let inner = &mut self.0;
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| inner.as_mut().poll(cx))) {
            Ok(Poll::Pending) => Poll::Pending,
            Ok(Poll::Ready(value)) => Poll::Ready(Ok(value)),
            Err(payload) => Poll::Ready(Err(payload
                .downcast_ref::<&str>()
                .map(|s| (*s).to_owned())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "non-string panic".into()))),
        }
    }
}

fn drive<'a>(
    h: &'a Harness,
    owner: &'a ComposedFreshAdmission<'_, '_, '_>,
    admitted: [AdmittedSession; 2],
    targets: [EntityRef; 2],
) -> Pin<Box<dyn Future<Output = TestResult> + 'a>> {
    Box::pin(async move {
        let planned = PLAN.lock().map_err(debug)?.take().ok_or("no plan")?;
        let result = conform(h, owner, admitted, targets, planned)
            .await
            .map_err(|e| e.to_string());
        *OUTCOME.lock().map_err(debug)? = Some(result);
        Ok(())
    })
}

fn uuid(bytes: [u8; 16]) -> sqlx::types::Uuid {
    sqlx::types::Uuid::from_bytes(bytes)
}

/// Durable state the invariants compare: per table digests of one character's and its
/// Account's rows, built once from the catalogue so new tables are covered without edits.
struct Probes {
    owned_rows: String,
    negative_balances: String,
}

impl Probes {
    async fn new(pool: &sqlx::PgPool) -> TestResult<Self> {
        let owned: Vec<(String, String)> = sqlx::query_as(
            "SELECT c.table_name::text, c.column_name::text FROM information_schema.columns c \
             JOIN information_schema.tables t USING (table_schema, table_name) \
             WHERE c.table_schema = current_schema() AND t.table_type = 'BASE TABLE' \
             AND c.data_type = 'uuid' AND c.column_name IN ('character_id', 'account_id') \
             ORDER BY 1, 2",
        )
        .fetch_all(pool)
        .await?;
        let digests: Vec<String> = owned
            .iter()
            .map(|(table, column)| {
                let parameter = if column == "character_id" { "$1" } else { "$2" };
                format!(
                    "'{table}.{column}', (SELECT md5(coalesce(string_agg(r::text, '|' \
                     ORDER BY r::text), '')) FROM \"{table}\" r WHERE r.\"{column}\" = {parameter})"
                )
            })
            .collect();
        // jsonb_build_object takes at most 100 arguments; merge objects of 50 pairs.
        let owned_rows = digests
            .chunks(50)
            .map(|chunk| format!("jsonb_build_object({})", chunk.join(", ")))
            .collect::<Vec<_>>()
            .join(" || ");
        let balances: Vec<(String, String)> = sqlx::query_as(
            "SELECT c.table_name::text, c.column_name::text FROM information_schema.columns c \
             JOIN information_schema.tables t USING (table_schema, table_name) \
             WHERE c.table_schema = current_schema() AND t.table_type = 'BASE TABLE' \
             AND c.data_type IN ('bigint', 'integer', 'smallint', 'numeric') \
             AND c.column_name ~ '^(.*_)?(balance|gold|coins)$' ORDER BY 1, 2",
        )
        .fetch_all(pool)
        .await?;
        let negative_balances = if balances.is_empty() {
            "SELECT NULL::text WHERE false".to_owned()
        } else {
            balances
                .iter()
                .map(|(table, column)| {
                    format!(
                        "SELECT '{table}.{column}' WHERE EXISTS \
                         (SELECT 1 FROM \"{table}\" WHERE \"{column}\" < 0)"
                    )
                })
                .collect::<Vec<_>>()
                .join(" UNION ALL ")
        };
        Ok(Self {
            owned_rows: format!("SELECT {owned_rows}"),
            negative_balances,
        })
    }

    async fn owned(
        &self,
        pool: &sqlx::PgPool,
        character: [u8; 16],
        account: [u8; 16],
    ) -> TestResult<BTreeMap<String, Option<String>>> {
        let value: serde_json::Value =
            sqlx::query_scalar(sqlx::AssertSqlSafe(self.owned_rows.as_str()))
                .bind(uuid(character))
                .bind(uuid(account))
                .fetch_one(pool)
                .await?;
        Ok(serde_json::from_value(value)?)
    }

    async fn negative(&self, pool: &sqlx::PgPool) -> TestResult<Vec<String>> {
        Ok(
            sqlx::query_scalar(sqlx::AssertSqlSafe(self.negative_balances.as_str()))
                .fetch_all(pool)
                .await?,
        )
    }
}

fn changed(
    before: &BTreeMap<String, Option<String>>,
    after: &BTreeMap<String, Option<String>>,
) -> Vec<String> {
    before
        .keys()
        .chain(after.keys())
        .filter(|key| before.get(*key) != after.get(*key))
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

async fn seed_profile(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    profile: Profile,
    actor: AdmittedSession,
    actor_account: [u8; 16],
    other_account: [u8; 16],
    world: [u8; 16],
) -> TestResult {
    let character = actor
        .item_fence
        .ok_or("acting item fence")?
        .character_id
        .as_bytes()
        .to_owned();
    if profile == Profile::NoVocation {
        // The shared fixture creates its characters with a creation vocation. A root with no
        // creation vocation and no build row is the durable `none` seed (migrations 0030 and
        // 2890), the state of every character created before the creation choice existed.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM game_character_build_state WHERE character_id = $1")
            .bind(uuid(character))
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE game_character_roots SET creation_vocation = NULL WHERE character_id = $1",
        )
        .bind(uuid(character))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
    }
    let vocation: Option<String> = sqlx::query_scalar(
        "SELECT vocation FROM game_character_build_state WHERE character_id = $1",
    )
    .bind(uuid(character))
    .fetch_optional(&h.pool)
    .await?;
    if profile == Profile::NoVocation && vocation.as_deref().is_some_and(|v| v != "none") {
        return Err(format!("the acting character has vocation {vocation:?}").into());
    }
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    // The peer always has money, so a transfer out of it would show.
    let mut funded = vec![other_account];
    if profile != Profile::ZeroBalance {
        funded.push(actor_account);
    }
    for account in funded {
        sqlx::query(
            "INSERT INTO game_account_bank_balances(account_id, world_id, balance, last_entry_id) \
             VALUES($1, $2, 100000, gen_random_uuid())",
        )
        .bind(uuid(account))
        .bind(uuid(world))
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    if profile == Profile::FullCapacity {
        let (_, carried) = self::carried(owner, actor).await?;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO game_adm_g10_capacity(character_id, capacity_centi_ounces, \
             build_occurrence_id) VALUES($1, $2, gen_random_uuid())",
        )
        .bind(uuid(character))
        .bind(i64::try_from(carried)?)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        let (capacity, carried) = self::carried(owner, actor).await?;
        if capacity != carried {
            return Err(format!("full capacity fixture: {carried} of {capacity}").into());
        }
    }
    Ok(())
}

/// The ids of rows the other player owns, for payloads that name them.
async fn owned_ids(h: &Harness, character: [u8; 16]) -> TestResult<Vec<[u8; 16]>> {
    let items: Vec<sqlx::types::Uuid> = sqlx::query_scalar(
        "SELECT item_instance_id FROM game_item_container_slots WHERE character_id = $1 \
         UNION SELECT item_instance_id FROM game_item_container_entries WHERE character_id = $1 \
         ORDER BY 1 LIMIT 16",
    )
    .bind(uuid(character))
    .fetch_all(&h.pool)
    .await?;
    let mut ids = vec![character];
    ids.extend(items.into_iter().map(|id| id.into_bytes()));
    Ok(ids)
}

struct Answer {
    status: CommandStatus,
    payload: Vec<u8>,
}

enum Reply {
    Result(Answer),
    /// The server closed the stream before answering.
    Closed,
    TimedOut,
}

async fn send(
    stream: &mut DuplexStream,
    generation: u64,
    command_id: u64,
    step: &Step,
) -> TestResult<Reply> {
    let frame = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id,
            command_type: step.command,
            payload: &step.payload,
        },
    )
    .map_err(debug)?;
    if write_frame(stream, &frame).await.is_err() {
        return Ok(Reply::Closed);
    }
    let answer = tokio::time::timeout(STEP_DEADLINE, async {
        loop {
            let Ok(bytes) = read_frame(stream).await else {
                return Ok(Reply::Closed);
            };
            let frame = decode_wire_envelope(&bytes).map_err(debug)?;
            match frame.message_type() {
                MessageType::CommandResult => {
                    let result = decode_command_result(frame.payload()).map_err(debug)?;
                    if result.command_id == command_id {
                        return Ok(Reply::Result(Answer {
                            status: result.status,
                            payload: result.payload.to_vec(),
                        }));
                    }
                }
                MessageType::LivenessProbe => {
                    super::qengine_rewards_fixtures::acknowledge_probe(
                        stream,
                        generation,
                        frame.payload(),
                    )
                    .await?;
                }
                _ => {}
            }
        }
    })
    .await;
    match answer {
        Ok(reply) => reply,
        Err(_) => Ok(Reply::TimedOut),
    }
}

/// Whether the root's holder can be checked out within the bound once the step has answered.
/// The fixture's own selection plus every offered capability the actor can join with, found by
/// bisecting the offered set; returns the capabilities left out.
async fn joinable_selection(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: AdmittedSession,
) -> TestResult<(SelectedCapabilities, Vec<u32>)> {
    let offered = owner.offered_capabilities();
    let mut chosen: Vec<u32> = offered
        .iter()
        .map(|c| c.id)
        .filter(|&id| actor.continuity.selected_capabilities.contains(id))
        .collect();
    let mut pending = vec![
        offered
            .iter()
            .map(|c| c.id)
            .filter(|id| !chosen.contains(id))
            .collect::<Vec<_>>(),
    ];
    let mut excluded = Vec::new();
    while let Some(group) = pending.pop() {
        if group.is_empty() {
            continue;
        }
        let trial = [chosen.as_slice(), group.as_slice()].concat();
        if let Some(selection) = SelectedCapabilities::select(offered, &trial) {
            let mut probe = actor;
            probe.continuity.selected_capabilities = selection;
            if joins(owner, probe).await? {
                chosen = trial;
                continue;
            }
        }
        if let [single] = group.as_slice() {
            excluded.push(*single);
        } else {
            let (left, right) = group.split_at(group.len() / 2);
            pending.push(right.to_vec());
            pending.push(left.to_vec());
        }
    }
    excluded.sort_unstable();
    let selection = SelectedCapabilities::select(offered, &chosen).ok_or("joinable selection")?;
    Ok((selection, excluded))
}

/// Whether a connection with this selection gets past the join: its first frame is not a
/// protocol error.
async fn joins(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<bool> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = DurabilityRoot::with_holder_owner(CatchUnwind(Box::pin(async move {
        serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await
    })));
    let reading = async move {
        let first = tokio::time::timeout(STEP_DEADLINE, read_frame(&mut client)).await;
        drop(client);
        first
    };
    let (end, first) = tokio::join!(serving, reading);
    end.map_err(|_| "join probe panicked")?;
    Ok(match first {
        Ok(Ok(frame)) => {
            decode_wire_envelope(&frame).map_err(debug)?.message_type()
                != MessageType::ProtocolError
        }
        _ => false,
    })
}

/// The actor's (capacity, carried weight) in centi-ounces. The read is gated on the capacity
/// capability, which this World may not offer, so it is asked for on a copy of the session.
async fn carried(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: AdmittedSession,
) -> TestResult<(u64, u64)> {
    let mut probe = actor;
    // Capacity requires the inventory domains; this is the trade capacity fixture's set.
    probe.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[4, 6, 21, 60, CAPABILITY_INVENTORY_CAPACITY_V1],
    )
    .filter(|selected| selected.contains(CAPABILITY_INVENTORY_CAPACITY_V1))
    .ok_or("select the capacity capability")?;
    // The read is advisory: a concurrent clock or scope change refuses it, so poll.
    let deadline = tokio::time::Instant::now() + HOLDER_DEADLINE;
    loop {
        if let Some(read) = owner.observe_own_carried(probe).await {
            return Ok(read);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("the actor's carried weight within {HOLDER_DEADLINE:?}").into());
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

async fn holder_idle(root: &DurabilityRoot) -> TestResult<bool> {
    use crate::durability::CheckoutOutcome;
    let deadline = tokio::time::Instant::now() + HOLDER_DEADLINE;
    loop {
        match root.checkout_semantic_pass().checkout_outcome() {
            CheckoutOutcome::Acquired(pass) => {
                pass.run(|_, _| Box::pin(async { Ok(()) })).await?;
                return Ok(true);
            }
            CheckoutOutcome::Busy(_) if tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            CheckoutOutcome::Busy(_) => return Ok(false),
            CheckoutOutcome::Failed(error) => return Err(debug(error).into()),
        }
    }
}

async fn conform(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: [AdmittedSession; 2],
    targets: [EntityRef; 2],
    (profile, plan): (Profile, Plan),
) -> TestResult<Outcome> {
    let [mut actor, other] = admitted;
    let account = |session: AdmittedSession| -> TestResult<[u8; 16]> {
        Ok(session.controller.ok_or("controller")?.account_id)
    };
    let fence = |session: AdmittedSession| -> TestResult<[u8; 16]> {
        Ok(*session
            .item_fence
            .ok_or("item fence")?
            .character_id
            .as_bytes())
    };
    let (actor_character, other_character) = (fence(actor)?, fence(other)?);
    let (actor_account, other_account) = (account(actor)?, account(other)?);
    let world = *actor.world_id.as_bytes();
    seed_profile(
        h,
        owner,
        profile,
        actor,
        actor_account,
        other_account,
        world,
    )
    .await?;
    // A client selects from what this World offers. Keep the largest offered set the actor
    // can still join with, so every command a real client could send is driven.
    let (selection, excluded) = joinable_selection(owner, actor).await?;
    actor.continuity.selected_capabilities = selection.clone();
    let selected = |command: u32| selection.command_selected(command);
    let registered = generator::registered_command_ids()?;
    eprintln!(
        "COMMAND_CONFORMANCE_SELECTION selected={} registered={} typed_selected={:?} \
         unjoinable_capabilities={excluded:?}",
        registered.iter().filter(|&&c| selected(c)).count(),
        registered.len(),
        generator::GENERATORS
            .iter()
            .filter(
                |(command, generator)| *generator != generator::Gen::Schemaless
                    && selected(*command)
            )
            .map(|(command, _)| command)
            .collect::<Vec<_>>(),
    );
    let probes = Probes::new(&h.pool).await?;
    let generated = World {
        own: targets[0],
        other: targets[1],
        other_ids: [owned_ids(h, other_character).await?, vec![other_account]].concat(),
        own_ids: owned_ids(h, actor_character).await?,
    };
    let steps = match plan {
        Plan::Explore { seed, steps } => {
            generator::sequence(&mut Rng::new(seed), &generated, steps, selected)
        }
        Plan::Replay(steps) => steps,
    };

    let mut violations = Vec::new();
    let mut answers: Vec<Option<(u64, Answer)>> = Vec::with_capacity(steps.len());
    // FND-02 §13: only the latest terminal outcome is retained, so replaying an older
    // CommandId is a protocol violation the server answers with COMMAND_OUTCOME_EXPIRED.
    let mut expired_replays = std::collections::BTreeSet::new();
    let mut at = 0;
    let mut segment = 0_usize;
    'segments: while at < steps.len() {
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let start = actor;
        // Each step is bounded by STEP_DEADLINE; past this the serve loop itself is stuck.
        let segment_deadline =
            STEP_DEADLINE * u32::try_from(steps.len() - at + 2).unwrap_or(u32::MAX);
        let serving = DurabilityRoot::with_holder_owner(CatchUnwind(Box::pin(async move {
            serve_admitted(&mut server, start, owner, IDLE_LIVENESS).await
        })));
        let generation = start.continuity.connection_generation;
        let mut next = start.continuity.next_command_id;
        let mut joined = false;
        let driving = async {
            let mut closed_by = None;
            // The join snapshot comes first; a protocol error instead is a refused join.
            let first = tokio::time::timeout(STEP_DEADLINE, read_frame(&mut client)).await;
            joined = matches!(first, Ok(Ok(bytes))
                if decode_wire_envelope(&bytes).map_err(debug)?.message_type()
                    != MessageType::ProtocolError);
            while joined && at < steps.len() {
                let step = &steps[at];
                let other_before = probes
                    .owned(&h.pool, other_character, other_account)
                    .await?;
                let own_before = probes
                    .owned(&h.pool, actor_character, actor_account)
                    .await?;
                // An unoffered command is a client protocol violation, not a dispatch input.
                if !selected(step.command) {
                    answers.push(None);
                    at += 1;
                    continue;
                }
                let context = |error: Box<dyn std::error::Error>| {
                    format!("step {at} {}: {error}", step.encode())
                };
                let (_, carried_before) = carried(owner, actor).await.map_err(context)?;
                let (command_id, frame_generation) = match (step.replay_of, step.class) {
                    (Some(original), _) => match answers.get(original) {
                        Some(Some((id, _))) => {
                            if answers.iter().rposition(Option::is_some) != Some(original) {
                                expired_replays.insert(at);
                            }
                            (*id, generation)
                        }
                        // The original never answered; there is nothing to replay.
                        _ => {
                            answers.push(None);
                            at += 1;
                            continue;
                        }
                    },
                    (None, InputClass::StaleGeneration) => (next, generation.wrapping_add(1)),
                    (None, _) => (next, generation),
                };
                let reply = send(&mut client, frame_generation, command_id, step).await?;
                let mut fail = |invariant: &'static str, detail: String| {
                    violations.push(Violation {
                        invariant,
                        command: step.command,
                        class: step.class,
                        step: at,
                        detail,
                    });
                };
                let answer = match reply {
                    Reply::Result(answer) => answer,
                    Reply::Closed => {
                        closed_by = Some(at);
                        answers.push(None);
                        at += 1;
                        break;
                    }
                    Reply::TimedOut => {
                        fail("holder", format!("no result within {STEP_DEADLINE:?}"));
                        answers.push(None);
                        at = steps.len();
                        break;
                    }
                };
                let expired = expired_replays.contains(&at);
                if step.class.is_protocol_violation()
                    || expired && answer.status != CommandStatus::DuplicateOutcomeExpired
                {
                    fail(
                        "disconnect",
                        format!("a protocol violation was answered {:?}", answer.status),
                    );
                }
                if let Some(original) = step.replay_of {
                    if let Some(Some((_, first))) = answers.get(original).filter(|_| !expired) {
                        if answer.status != CommandStatus::DuplicateReplay
                            || answer.payload != first.payload
                        {
                            fail(
                                "replay",
                                format!(
                                    "replay answered {:?} {:02x?}, original {:?} {:02x?}",
                                    answer.status, answer.payload, first.status, first.payload
                                ),
                            );
                        }
                    }
                    let own_after = probes
                        .owned(&h.pool, actor_character, actor_account)
                        .await?;
                    let applied = changed(&own_before, &own_after);
                    if !applied.is_empty() {
                        fail("replay", format!("the replay changed {applied:?}"));
                    }
                } else if command_id == next {
                    next += 1;
                }
                let (capacity, after) = carried(owner, actor).await.map_err(context)?;
                if after > capacity && after > carried_before {
                    fail(
                        "capacity",
                        format!("carried {carried_before} -> {after} of capacity {capacity}"),
                    );
                }
                let negative = probes.negative(&h.pool).await?;
                if !negative.is_empty() {
                    fail("balance", format!("negative values in {negative:?}"));
                }
                if !holder_idle(&h.root).await? {
                    fail(
                        "holder",
                        format!("holder busy {HOLDER_DEADLINE:?} after the reply"),
                    );
                }
                let other_after = probes
                    .owned(&h.pool, other_character, other_account)
                    .await?;
                let touched = changed(&other_before, &other_after);
                if !touched.is_empty() {
                    fail("other_player", format!("changed {touched:?}"));
                }
                answers.push((step.replay_of.is_none()).then_some((command_id, answer)));
                at += 1;
            }
            // The server may already have closed its end.
            let _ = client.shutdown().await;
            let mut sink = [0; 4096];
            while client.read(&mut sink).await.is_ok_and(|read| read != 0) {}
            Ok::<_, Box<dyn std::error::Error>>(closed_by)
        };
        let Ok((end, closed_by)) =
            tokio::time::timeout(segment_deadline, async { tokio::join!(serving, driving) }).await
        else {
            let index = at.min(steps.len() - 1);
            violations.push(Violation {
                invariant: "holder",
                command: steps[index].command,
                class: steps[index].class,
                step: index,
                detail: format!("the connection did not end within {segment_deadline:?}"),
            });
            break;
        };
        let closed_by = closed_by?;
        if !joined {
            if segment == 0 {
                return Err(format!("the actor's first connection was refused: {end:?}").into());
            }
            // A session that cannot be served again after a close ends the run.
            eprintln!("COMMAND_CONFORMANCE_REJOIN_REFUSED step={at} segment={segment}");
            break;
        }
        segment += 1;
        let end = match end {
            Ok(end) => end,
            Err(panic) => {
                let index = closed_by
                    .unwrap_or(at.saturating_sub(1))
                    .min(steps.len() - 1);
                violations.push(Violation {
                    invariant: "panic",
                    command: steps[index].command,
                    class: steps[index].class,
                    step: index,
                    detail: panic,
                });
                break 'segments;
            }
        };
        let Some(index) = closed_by else {
            match end {
                ConnectionEnd::AdmittedThenDisconnected(current) => {
                    actor = current;
                    continue;
                }
                other_end => return Err(format!("the client's close ended {other_end:?}").into()),
            }
        };
        let step = &steps[index];
        match end {
            ConnectionEnd::AdmittedThenClosed(current, error) => {
                // A protocol close is the conforming answer to a protocol violation, and is
                // allowed for bytes the command does not decode.
                if !(step.class.is_protocol_violation()
                    || expired_replays.contains(&index)
                    || matches!(step.class, InputClass::Schemaless | InputClass::OtherPlayer))
                {
                    violations.push(Violation {
                        invariant: "disconnect",
                        command: step.command,
                        class: step.class,
                        step: index,
                        detail: format!("closed with {error:?}"),
                    });
                }
                actor = current;
            }
            other_end => {
                let detail = format!("{other_end:?}");
                violations.push(Violation {
                    invariant: "disconnect",
                    command: step.command,
                    class: step.class,
                    step: index,
                    detail: detail.chars().take(160).collect(),
                });
                match other_end {
                    ConnectionEnd::AdmittedThenDisconnected(current)
                    | ConnectionEnd::AdmittedThenControlLost(current)
                    | ConnectionEnd::AdmittedThenLoggedOut(current) => actor = current,
                    _ => break 'segments,
                }
            }
        }
        // The connection is gone; the run continues on a new connection of the same session.
        // A later segment that cannot join ends it.
    }
    let _ = other;
    let mut statuses = BTreeMap::new();
    for (_, answer) in answers.iter().flatten() {
        *statuses
            .entry(format!("{:?}", answer.status))
            .or_insert(0_usize) += 1;
    }
    eprintln!("COMMAND_CONFORMANCE_ANSWERS {statuses:?}");
    Ok(Outcome { steps, violations })
}
