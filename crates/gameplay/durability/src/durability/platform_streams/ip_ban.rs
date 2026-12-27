//! IP bans v2: the durable address projection, its fenced decisions and the admission gate.
//!
//! The state row's lock orders every decision and every cursor move, across nodes too. Freshness
//! comes only from a Platform checkpoint whose complete prefix is applied here; a page that proves
//! nothing leaves the old proof to run out, and then no connection is admitted.
use super::super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::super::db::{
    begin_semantic_transaction, commit_semantic_read, commit_semantic_transaction,
};
use super::super::runtime_scope_assignment::{NodeIncarnationProof, prove_current_incarnation};
use super::super::{DurabilityError, DurabilityRoot};
use super::enforcement_transport::{PENDING_SCAN_INTERVAL_MS, PENDING_SCAN_LIMIT, Publication};
use super::enforcement_wire::{
    Code, EnforcementResult, Intent, RuntimeEffect, State, StreamState, digest,
};
use super::ip_ban_wire::{
    CAPABILITY, Checkpoint, ConnectionSource, IpBanCommand, RESULT_SCHEMA, StreamPosition,
    encode_result, parse_result,
};
use sqlx::Row;

type Tx<'a> = sqlx::Transaction<'a, sqlx::Postgres>;

/// What one served page says about the journal.
#[derive(Clone)]
pub struct Page {
    pub after: Option<String>,
    pub items: usize,
    pub next: Option<String>,
    pub checkpoint: Checkpoint,
}

pub enum Action {
    /// The cursor of the next command page, or of the next reconcile page.
    Cursor {
        reconcile: bool,
    },
    /// Whether a page extends the stored journal. Asked before its first command is decided, so a
    /// page of another epoch changes no ban.
    Examine(Page),
    /// One command as served; its receipt is durable when this returns.
    Decide(Vec<u8>),
    /// A page whose every command is decided.
    Advance(Page),
    AdvanceReconcile {
        after: Option<String>,
        next: Option<String>,
    },
    /// Accepted expiries whose ban may have ended by now.
    Due,
    /// The oldest result Platform has not answered.
    Next,
    Delivered {
        position: i64,
        accepted: bool,
    },
    /// The current result of an operation.
    Lookup {
        operation: String,
    },
    /// Platform holds no current result: attest the same facts for the current generation.
    Reattest {
        operation: String,
    },
}

pub enum Reply {
    Cursor(Option<String>),
    Done,
    /// Another node moved the cursor first; its next page proves the state.
    Moved,
    /// The page did not extend a gapless, current journal. Its reason is a closed token.
    Unproven(&'static str),
    Commands(Vec<Vec<u8>>),
    Result(Option<Vec<u8>>),
    Publication(Option<(i64, Publication)>),
}

/// Whether the connection may be admitted at this moment of the database clock.
pub(in crate::durability) async fn admits(
    tx: &mut sqlx::PgConnection,
    source: ConnectionSource,
) -> Result<bool, DurabilityError> {
    let ConnectionSource::Checked(source) = source else {
        return Ok(true);
    };
    Ok(sqlx::query_scalar("SELECT game_ip_ban_admits($1)")
        .bind(source.map(|source| source.literal()))
        .fetch_one(tx)
        .await?)
}

struct Settings {
    enabled: bool,
    policy: Option<i64>,
    uncertainty: i64,
}
async fn settings(tx: &mut Tx<'_>) -> Result<Settings, DurabilityError> {
    let row = sqlx::query("SELECT enabled,supported_policy_revision,clock_uncertainty_ms FROM game_platform_ip_ban_configuration WHERE singleton")
        .fetch_one(&mut **tx).await?;
    Ok(Settings {
        enabled: row.try_get("enabled")?,
        policy: row.try_get("supported_policy_revision")?,
        uncertainty: row.try_get("clock_uncertainty_ms")?,
    })
}

/// Game's clock with its proven bound: a ban starts at the latest and ends at the earliest
/// possible moment.
#[derive(Clone, Copy)]
struct Now {
    ms: i64,
    uncertainty: i64,
}
impl Now {
    fn may_have_reached(self, at: i64) -> bool {
        at <= self.ms.saturating_add(self.uncertainty)
    }
    fn has_passed(self, at: i64) -> bool {
        at <= self.ms.saturating_sub(self.uncertainty)
    }
    fn window(self, start: i64, end: i64) -> StreamState {
        if self.has_passed(end) {
            StreamState::Expired
        } else if self.may_have_reached(start) {
            StreamState::Active
        } else {
            StreamState::Pending
        }
    }
}
async fn now(tx: &mut Tx<'_>, uncertainty: i64) -> Result<Now, DurabilityError> {
    let ms: i64 = sqlx::query_scalar("SELECT game_platform_enforcement_now_ms()")
        .fetch_one(&mut **tx)
        .await?;
    if ms <= 0 {
        return Err(DurabilityError::Unavailable);
    }
    Ok(Now { ms, uncertainty })
}

struct Lineage {
    revision: i64,
    address: String,
    state: StreamState,
    start: i64,
    end: i64,
}
impl Lineage {
    fn view(&self, now: Now) -> StreamState {
        match self.state {
            StreamState::Active | StreamState::Pending => now.window(self.start, self.end),
            ended => ended,
        }
    }
}
async fn lineage(tx: &mut Tx<'_>, stream: &str) -> Result<Option<Lineage>, DurabilityError> {
    let row = sqlx::query("SELECT decision_revision,source_address,state,effective_at_ms,expires_at_ms FROM game_platform_ip_ban_streams WHERE sanction_stream_id=$1::uuid")
        .bind(stream).fetch_optional(&mut **tx).await?;
    row.map(|row| {
        Ok(Lineage {
            revision: row.try_get("decision_revision")?,
            address: row.try_get("source_address")?,
            state: match row.try_get::<&str, _>("state")? {
                "PENDING" => StreamState::Pending,
                "ACTIVE" => StreamState::Active,
                "REVOKED" => StreamState::Revoked,
                "EXPIRED" => StreamState::Expired,
                _ => return Err(DurabilityError::InvalidStoredState),
            },
            start: row.try_get("effective_at_ms")?,
            end: row.try_get("expires_at_ms")?,
        })
    })
    .transpose()
}

fn refusal(command: &IpBanCommand, current: Option<&Lineage>, policy: Option<i64>) -> Option<Code> {
    if policy.is_none_or(|supported| command.policy_revision > supported) {
        return Some(Code::CapabilityConflict);
    }
    // One lineage names one address for its whole life.
    if current.is_some_and(|current| current.address != command.source_address.literal()) {
        return Some(Code::OperationConflict);
    }
    let stale = match command.intent {
        Intent::Apply => current.is_some(),
        Intent::Replace | Intent::Revoke => current.is_none_or(|current| {
            current.revision >= command.decision_revision
                || Some(current.revision) != command.prior_decision_revision
        }),
        Intent::Expire => {
            current.is_none_or(|current| current.revision != command.decision_revision)
        }
    };
    stale.then_some(Code::StaleRevision)
}

/// Move the named lineage. Only an expiry that cannot be proven yet waits.
async fn move_lineage(
    tx: &mut Tx<'_>,
    command: &IpBanCommand,
    current: Option<&Lineage>,
    now: Now,
) -> Result<(State, StreamState, i64), DurabilityError> {
    let stream = &command.sanction_stream_id;
    match command.intent {
        Intent::Apply | Intent::Replace => {
            let (start, end) = command
                .effective_at_ms
                .zip(command.expires_at_ms)
                .ok_or(DurabilityError::InvalidStoredState)?;
            let state = now.window(start, end);
            sqlx::query("INSERT INTO game_platform_ip_ban_streams(sanction_stream_id,decision_revision,source_address,state,effective_at_ms,expires_at_ms,reason_code,policy_revision) VALUES($1::uuid,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT(sanction_stream_id) DO UPDATE SET decision_revision=EXCLUDED.decision_revision,state=EXCLUDED.state,effective_at_ms=EXCLUDED.effective_at_ms,expires_at_ms=EXCLUDED.expires_at_ms,reason_code=EXCLUDED.reason_code,policy_revision=EXCLUDED.policy_revision")
                .bind(stream).bind(command.decision_revision).bind(command.source_address.literal())
                .bind(state.wire()).bind(start).bind(end).bind(command.reason_code.map(i32::from))
                .bind(command.policy_revision).execute(&mut **tx).await?;
            let outcome = if command.intent == Intent::Apply {
                State::Applied
            } else {
                State::Replaced
            };
            Ok((outcome, state, end))
        }
        Intent::Revoke => {
            let current = current.ok_or(DurabilityError::InvalidStoredState)?;
            sqlx::query("UPDATE game_platform_ip_ban_streams SET decision_revision=$2,state='REVOKED' WHERE sanction_stream_id=$1::uuid")
                .bind(stream).bind(command.decision_revision).execute(&mut **tx).await?;
            Ok((State::Revoked, StreamState::Revoked, current.end))
        }
        Intent::Expire => {
            let current = current.ok_or(DurabilityError::InvalidStoredState)?;
            let state = current.view(now);
            match state {
                StreamState::Pending | StreamState::Active => {
                    Ok((State::AcceptedPending, state, current.end))
                }
                // A revocation at this revision already ended the ban and stays visible.
                _ => {
                    sqlx::query("UPDATE game_platform_ip_ban_streams SET state='EXPIRED' WHERE sanction_stream_id=$1::uuid AND state IN('PENDING','ACTIVE')")
                        .bind(stream).execute(&mut **tx).await?;
                    Ok((State::Expired, state, current.end))
                }
            }
        }
    }
}

async fn decide(
    tx: &mut Tx<'_>,
    raw: &[u8],
    generation: i64,
    settings: &Settings,
) -> Result<Vec<u8>, DurabilityError> {
    let command = IpBanCommand::parse(raw).ok_or(DurabilityError::InvalidStoredState)?;
    let hash = digest(raw);
    let previous = sqlx::query("SELECT command_bytes,result_bytes FROM game_platform_ip_ban_receipts WHERE operation_id=$1::uuid")
        .bind(&command.operation_id).fetch_optional(&mut **tx).await?;
    let mut revision = 1;
    if let Some(row) = &previous {
        let bytes: Vec<u8> = row.try_get("result_bytes")?;
        if row.try_get::<Vec<u8>, _>("command_bytes")? != raw {
            // Only the command first served under this operation has a result.
            sqlx::query("INSERT INTO game_platform_ip_ban_conflicts(operation_id,command_digest) VALUES($1::uuid,$2) ON CONFLICT DO NOTHING")
                .bind(&command.operation_id).bind(&hash).execute(&mut **tx).await?;
            return Ok(bytes);
        }
        let result = parse_result(&bytes).ok_or(DurabilityError::InvalidStoredState)?;
        if result.state != State::AcceptedPending {
            return Ok(bytes);
        }
        revision = result
            .receipt_revision
            .checked_add(1)
            .ok_or(DurabilityError::InvalidStoredState)?;
    }
    let current = lineage(tx, &command.sanction_stream_id).await?;
    let now = now(tx, settings.uncertainty).await?;
    let state = current
        .as_ref()
        .map_or(StreamState::None, |current| current.view(now));
    let mut result = EnforcementResult {
        schema: RESULT_SCHEMA.into(),
        operation_id: command.operation_id.clone(),
        sanction_stream_id: command.sanction_stream_id.clone(),
        command_digest: hash,
        receipt_revision: revision,
        state: State::Rejected,
        result_code: Code::Ok,
        accepted_decision_revision: current.as_ref().map_or(0, |current| current.revision),
        stream_state: state,
        effective_until_ms: current.as_ref().map(|current| current.end),
        runtime_effect: RuntimeEffect::None,
        capability_revision: CAPABILITY.into(),
        recovery_generation: generation,
        decided_at_ms: now.ms,
    };
    if let Some(code) = refusal(&command, current.as_ref(), settings.policy) {
        result.result_code = code;
    } else {
        let (outcome, state, end) = move_lineage(tx, &command, current.as_ref(), now).await?;
        result.state = outcome;
        result.accepted_decision_revision = command.decision_revision;
        result.stream_state = state;
        result.effective_until_ms = Some(end);
        match outcome {
            State::Applied | State::Replaced => {
                result.runtime_effect = RuntimeEffect::OnNextAdmission;
            }
            State::AcceptedPending => result.result_code = Code::PendingExpiry,
            _ => {}
        }
    }
    if !matches!(
        result.stream_state,
        StreamState::Pending | StreamState::Active
    ) {
        result.effective_until_ms = None;
    }
    let due = (result.state == State::AcceptedPending).then(|| {
        let ended = result
            .effective_until_ms
            .unwrap_or(now.ms)
            .saturating_add(settings.uncertainty);
        ended.max(now.ms.saturating_add(PENDING_SCAN_INTERVAL_MS))
    });
    if let (Some(due), Some(row)) = (due, &previous) {
        // Still waiting: the accepted result stands and only the next look moves.
        sqlx::query("UPDATE game_platform_ip_ban_receipts SET pending_retry_at_ms=$2 WHERE operation_id=$1::uuid")
            .bind(&command.operation_id).bind(due).execute(&mut **tx).await?;
        return Ok(row.try_get("result_bytes")?);
    }
    let bytes = encode_result(&result).ok_or(DurabilityError::InvalidStoredState)?;
    sqlx::query("INSERT INTO game_platform_ip_ban_receipts(operation_id,sanction_stream_id,command_bytes,command_digest,result_bytes,pending_retry_at_ms) VALUES($1::uuid,$2::uuid,$3,$4,$5,$6) ON CONFLICT(operation_id) DO UPDATE SET result_bytes=EXCLUDED.result_bytes,pending_retry_at_ms=EXCLUDED.pending_retry_at_ms")
        .bind(&result.operation_id).bind(&result.sanction_stream_id).bind(raw)
        .bind(&result.command_digest).bind(&bytes).bind(due).execute(&mut **tx).await?;
    publish(tx, &result, &bytes).await?;
    Ok(bytes)
}

async fn publish(
    tx: &mut Tx<'_>,
    result: &EnforcementResult,
    bytes: &[u8],
) -> Result<(), DurabilityError> {
    sqlx::query("INSERT INTO game_platform_ip_ban_results(operation_id,recovery_generation,receipt_revision,result_bytes) VALUES($1::uuid,$2,$3,$4)")
        .bind(&result.operation_id).bind(result.recovery_generation)
        .bind(i32::from(result.receipt_revision)).bind(bytes).execute(&mut **tx).await?;
    Ok(())
}

async fn reattest(
    tx: &mut Tx<'_>,
    operation: &str,
    generation: i64,
) -> Result<(), DurabilityError> {
    let bytes: Vec<u8> = sqlx::query_scalar(
        "SELECT result_bytes FROM game_platform_ip_ban_receipts WHERE operation_id=$1::uuid",
    )
    .bind(operation)
    .fetch_one(&mut **tx)
    .await?;
    let mut result = parse_result(&bytes).ok_or(DurabilityError::InvalidStoredState)?;
    if result.recovery_generation == generation {
        // Platform lost an answer it had given. A refused result stays with the operator.
        sqlx::query("UPDATE game_platform_ip_ban_results SET acknowledged=false WHERE operation_id=$1::uuid AND recovery_generation=$2 AND receipt_revision=$3 AND acknowledged AND NOT held")
            .bind(operation).bind(generation).bind(i32::from(result.receipt_revision))
            .execute(&mut **tx).await?;
        return Ok(());
    }
    sqlx::query("UPDATE game_platform_ip_ban_results SET held=true WHERE operation_id=$1::uuid AND NOT acknowledged AND NOT held")
        .bind(operation).execute(&mut **tx).await?;
    result.recovery_generation = generation;
    let bytes = encode_result(&result).ok_or(DurabilityError::InvalidStoredState)?;
    sqlx::query(
        "UPDATE game_platform_ip_ban_receipts SET result_bytes=$2 WHERE operation_id=$1::uuid",
    )
    .bind(operation)
    .bind(&bytes)
    .execute(&mut **tx)
    .await?;
    publish(tx, &result, &bytes).await
}

struct Journal {
    epoch: i64,
    position: i64,
}
impl Journal {
    fn cursor(&self) -> Option<String> {
        (self.position > 0).then(|| {
            StreamPosition {
                epoch: self.epoch,
                position: self.position,
            }
            .cursor()
        })
    }
}

/// `Err` names why the page cannot extend this journal without a gap.
fn extended(
    journal: &Journal,
    items: usize,
    next: Option<StreamPosition>,
    checkpoint: Checkpoint,
) -> Result<i64, &'static str> {
    // A new epoch is a Platform restore. Its journal is read from the start again, which an
    // operator allows by setting the position to zero after the restore review.
    if checkpoint.stream_epoch < journal.epoch
        || (journal.position > 0 && checkpoint.stream_epoch != journal.epoch)
    {
        return Err("ip_ban_epoch");
    }
    let items = i64::try_from(items).map_err(|_| "ip_ban_gap")?;
    match next {
        None if checkpoint.through_position == journal.position => Ok(journal.position),
        Some(next)
            if next.epoch == checkpoint.stream_epoch
                && next.position <= checkpoint.through_position
                && next
                    .position
                    .checked_sub(journal.position)
                    .is_some_and(|step| step >= items.max(1)) =>
        {
            Ok(next.position)
        }
        _ => Err("ip_ban_gap"),
    }
}

/// The position a page moves the journal to, or why it does not: `Moved` or `Unproven`.
async fn examine(
    tx: &mut Tx<'_>,
    journal: &Journal,
    page: &Page,
) -> Result<Result<i64, Reply>, DurabilityError> {
    if page.after != journal.cursor() {
        return Ok(Err(Reply::Moved));
    }
    let next = match &page.next {
        Some(next) => Some(StreamPosition::parse(next).ok_or(DurabilityError::InvalidStoredState)?),
        None => None,
    };
    match extended(journal, page.items, next, page.checkpoint) {
        Ok(position) => Ok(Ok(position)),
        Err(reason) => {
            // The old proof does not cover what this page contradicts.
            sqlx::query("UPDATE game_platform_ip_ban_state SET checkpoint_position=NULL,checkpoint_complete_ms=NULL,checkpoint_generation=NULL WHERE singleton")
                .execute(&mut **tx).await?;
            Ok(Err(Reply::Unproven(reason)))
        }
    }
}

async fn advance(
    tx: &mut Tx<'_>,
    journal: &Journal,
    page: &Page,
    generation: i64,
    settings: &Settings,
) -> Result<Reply, DurabilityError> {
    let position = match examine(tx, journal, page).await? {
        Ok(position) => position,
        Err(reply) => return Ok(reply),
    };
    let checkpoint = page.checkpoint;
    sqlx::query(
        "UPDATE game_platform_ip_ban_state SET stream_epoch=$1,stream_position=$2 WHERE singleton",
    )
    .bind(checkpoint.stream_epoch)
    .bind(position)
    .execute(&mut **tx)
    .await?;
    if position < checkpoint.through_position {
        return Ok(Reply::Done);
    }
    if !now(tx, settings.uncertainty)
        .await?
        .may_have_reached(checkpoint.complete_through_ms)
    {
        return Ok(Reply::Unproven("ip_ban_clock"));
    }
    sqlx::query("UPDATE game_platform_ip_ban_state SET checkpoint_position=$1,checkpoint_complete_ms=$2,checkpoint_generation=$3 WHERE singleton")
        .bind(checkpoint.through_position).bind(checkpoint.complete_through_ms).bind(generation)
        .execute(&mut **tx).await?;
    Ok(Reply::Done)
}

async fn act(
    tx: &mut Tx<'_>,
    action: Action,
    generation: i64,
    settings: &Settings,
) -> Result<Reply, DurabilityError> {
    let row = sqlx::query("SELECT stream_epoch,stream_position,reconcile_cursor FROM game_platform_ip_ban_state WHERE singleton FOR UPDATE")
        .fetch_one(&mut **tx).await?;
    let journal = Journal {
        epoch: row.try_get("stream_epoch")?,
        position: row.try_get("stream_position")?,
    };
    Ok(match action {
        Action::Cursor { reconcile: false } => Reply::Cursor(journal.cursor()),
        Action::Cursor { reconcile: true } => Reply::Cursor(row.try_get("reconcile_cursor")?),
        Action::Decide(raw) => {
            Reply::Result(Some(decide(tx, &raw, generation, settings).await?))
        }
        Action::Examine(page) => match examine(tx, &journal, &page).await? {
            Ok(_) => Reply::Done,
            Err(reply) => reply,
        },
        Action::Advance(page) => advance(tx, &journal, &page, generation, settings).await?,
        Action::AdvanceReconcile { after, next } => {
            sqlx::query("UPDATE game_platform_ip_ban_state SET reconcile_cursor=$2 WHERE singleton AND reconcile_cursor IS NOT DISTINCT FROM $1")
                .bind(after).bind(next).execute(&mut **tx).await?;
            Reply::Done
        }
        Action::Due => {
            let now = now(tx, settings.uncertainty).await?;
            Reply::Commands(sqlx::query_scalar("SELECT command_bytes FROM game_platform_ip_ban_receipts WHERE pending_retry_at_ms<=$1 ORDER BY pending_retry_at_ms,operation_id LIMIT $2")
                .bind(now.ms).bind(PENDING_SCAN_LIMIT as i64).fetch_all(&mut **tx).await?)
        }
        Action::Next => {
            let row = sqlx::query("SELECT delivery_position,operation_id::text,receipt_revision,result_bytes FROM game_platform_ip_ban_results WHERE NOT acknowledged AND NOT held ORDER BY delivery_position LIMIT 1")
                .fetch_optional(&mut **tx).await?;
            Reply::Publication(
                row.map(|row| {
                    Ok::<_, DurabilityError>((
                        row.try_get("delivery_position")?,
                        Publication {
                            operation: row.try_get("operation_id")?,
                            revision: u16::try_from(row.try_get::<i32, _>("receipt_revision")?)
                                .map_err(|_| DurabilityError::InvalidStoredState)?,
                            bytes: row.try_get("result_bytes")?,
                        },
                    ))
                })
                .transpose()?,
            )
        }
        Action::Delivered { position, accepted } => {
            sqlx::query("UPDATE game_platform_ip_ban_results SET acknowledged=$2,held=NOT $2 WHERE delivery_position=$1 AND NOT held")
                .bind(position).bind(accepted).execute(&mut **tx).await?;
            Reply::Done
        }
        Action::Lookup { operation } => Reply::Result(
            sqlx::query_scalar("SELECT result_bytes FROM game_platform_ip_ban_receipts WHERE operation_id=$1::uuid")
                .bind(operation).fetch_optional(&mut **tx).await?,
        ),
        Action::Reattest { operation } => {
            reattest(tx, &operation, generation).await?;
            Reply::Done
        }
    })
}

impl DurabilityRoot {
    /// One step of the IP ban transport under the recovery fence and the node's incarnation.
    /// Refused while the operator's configuration row does not enable the profile.
    pub async fn platform_ip_ban(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        action: Action,
    ) -> Result<Reply, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    if !prove_current_incarnation(&mut tx, &node).await? {
                        return Err(DurabilityError::Unavailable);
                    }
                    let settings = settings(&mut tx).await?;
                    if !settings.enabled || settings.policy.is_none() {
                        return Err(DurabilityError::Unavailable);
                    }
                    let generation = i64::try_from(recovery.recovery_generation)
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    let reply = act(&mut tx, action, generation, &settings).await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(reply)
                })
            })
            .await
    }

    /// Early answer for a connection; the deciding admission transaction asks again.
    pub async fn connection_source_admitted(
        &self,
        source: ConnectionSource,
    ) -> Result<bool, DurabilityError> {
        if matches!(source, ConnectionSource::Unchecked) {
            return Ok(true);
        }
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let admitted = admits(&mut tx, source).await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(admitted)
                })
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn checkpoint(epoch: i64, through: i64) -> Checkpoint {
        Checkpoint {
            stream_epoch: epoch,
            through_position: through,
            complete_through_ms: 1,
        }
    }

    #[test]
    fn only_a_gapless_page_of_the_known_epoch_extends_the_journal() {
        let at = |position| Some(StreamPosition { epoch: 3, position });
        let journal = Journal {
            epoch: 3,
            position: 10,
        };
        assert_eq!(extended(&journal, 2, at(12), checkpoint(3, 20)), Ok(12));
        assert_eq!(extended(&journal, 0, None, checkpoint(3, 10)), Ok(10));
        for (items, next, through) in [
            // Nothing served although the journal goes on, or although it was longer.
            (0, None, 11),
            (0, None, 9),
            // Fewer positions than commands, and a cursor past the proven mark.
            (3, at(12), 20),
            (1, at(21), 20),
            (1, at(10), 20),
        ] {
            assert_eq!(
                extended(&journal, items, next, checkpoint(3, through)),
                Err("ip_ban_gap")
            );
        }
        for epoch in [2, 4] {
            assert_eq!(
                extended(&journal, 0, None, checkpoint(epoch, 10)),
                Err("ip_ban_epoch")
            );
        }
        let reset = Journal {
            epoch: 3,
            position: 0,
        };
        assert_eq!(extended(&reset, 0, None, checkpoint(4, 0)), Ok(0));
        assert_eq!(
            extended(&reset, 0, None, checkpoint(2, 0)),
            Err("ip_ban_epoch"),
            "a reset position never lowers the highest epoch"
        );
    }

    #[test]
    fn an_uncertain_clock_starts_a_ban_early_and_ends_it_late() {
        let at = |ms| Now {
            ms,
            uncertainty: 10,
        };
        assert_eq!(at(989).window(1_000, 2_000), StreamState::Pending);
        assert_eq!(at(990).window(1_000, 2_000), StreamState::Active);
        assert_eq!(at(2_009).window(1_000, 2_000), StreamState::Active);
        assert_eq!(at(2_010).window(1_000, 2_000), StreamState::Expired);
    }
}
