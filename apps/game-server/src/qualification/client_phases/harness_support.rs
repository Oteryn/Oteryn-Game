//! Shared assertions for indexed qualification rows.

use super::TestResult;
mod recording;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::native_session::{LogoutOutcome, SessionError, read_frame};
use oteryn_protocol_oteryn::container_tree::STATE_DOMAIN_CONTAINER_VIEWS;
use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
use oteryn_protocol_oteryn::item_view::{
    STATE_DOMAIN_CHARACTER_INVENTORY, STATE_DOMAIN_OPEN_CONTAINER,
};
use oteryn_protocol_oteryn::logout::{LogoutResult, decode_logout_result};
use oteryn_protocol_oteryn::npc_service::{
    STATE_DOMAIN_NPC_CONVERSATION, STATE_DOMAIN_NPC_TRADE_WINDOW,
};
use oteryn_protocol_oteryn::quest_log::STATE_DOMAIN_QUEST_LOG;
use oteryn_protocol_oteryn::world_spatial::{
    ActorPosition, STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, StepDirection, StepDisposition,
};
use oteryn_protocol_oteryn::world_spatial_entities::{
    DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, DeltaSidecar, EntityFields, EntityKind, EntityRef,
    WorldSpatialEntity, decode_world_spatial_entities_delta_with_sidecar,
};
use oteryn_protocol_oteryn::{
    CommandStatus, Direction, MessageType, StateDeltaView, decode_command_result,
    decode_state_delta, decode_wire_envelope,
};
pub(super) use recording::{ObservedWire, RecordingWire};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct StepState {
    pub position: ActorPosition,
    pub sequence: u64,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct RefusedStepClock {
    pub last_step_ns: i128,
    pub duration_ns: i128,
    pub received_ns: i128,
    pub before_ns: i128,
    pub after_ns: i128,
}

impl RefusedStepClock {
    /// Read the last committed step and this refusal from the server's trace.
    /// A missing or ambiguous record never authorizes a retry.
    pub(super) fn read(
        log: &std::path::Path,
        session: &str,
        last_step: u64,
        refused: u64,
    ) -> TestResult<Self> {
        let log = std::fs::read_to_string(log)?;
        let record = |event: &str, id: u64| {
            let event = format!("event={event}");
            let session = format!("session={session}");
            let command = format!("command_id={id}");
            let mut lines = log.lines().filter(|line| {
                [&event, &session, &command]
                    .into_iter()
                    .all(|field| line.split_whitespace().any(|part| part == field.as_str()))
            });
            let line = lines
                .next()
                .ok_or_else(|| format!("missing {event} for {command}"))?;
            if lines.next().is_some() {
                return Err(format!("duplicate {event} for {command}"));
            }
            Ok(line)
        };
        let value = |line: &str, name: &str| -> TestResult<i128> {
            let prefix = format!("{name}=");
            Ok(line
                .split_whitespace()
                .find_map(|field| field.strip_prefix(&prefix))
                .ok_or_else(|| format!("missing server step clock field {name}"))?
                .parse()?)
        };
        let moved = record("qualification_step_moved", last_step)?;
        let refused = record("qualification_step_refused", refused)?;
        let last_step_ns = value(moved, "committed_ns")?;
        let duration_ns = value(moved, "duration_ns")?;
        if last_step_ns.checked_add(duration_ns) != Some(value(moved, "deadline_ns")?) {
            return Err("recorded movement deadline disagrees with commit and duration".into());
        }
        Ok(Self {
            last_step_ns,
            duration_ns,
            received_ns: value(refused, "received_ns")?,
            before_ns: value(refused, "before_ns")?,
            after_ns: value(refused, "after_ns")?,
        })
    }
}

pub(super) fn verify_too_early(
    before: StepState,
    after: StepState,
    result_sequence: u64,
    clock: RefusedStepClock,
) -> TestResult {
    if before.position != after.position {
        return Err("TooEarly changed actor position".into());
    }
    // Only the refused result may advance the sequence. Any intervening publication
    // changes the visible state and makes the retry unsafe.
    if before.sequence.checked_add(1) != Some(result_sequence) || after.sequence != result_sequence
    {
        return Err("TooEarly changed server-sequenced state".into());
    }
    if clock.before_ns != clock.after_ns {
        return Err("TooEarly changed the server step clock".into());
    }
    let deadline = clock
        .last_step_ns
        .checked_add(clock.duration_ns)
        .filter(|deadline| clock.duration_ns > 0 && *deadline == clock.before_ns)
        .ok_or("TooEarly has no matching committed server deadline")?;
    // Server receipt cannot precede the send. Requiring receipt to be early proves
    // the send was early on the same authoritative clock, without clock alignment.
    if clock.received_ns >= deadline {
        return Err("TooEarly refused a step already ready on the server clock".into());
    }
    Ok(())
}

type MechanicLogoutReport = (Option<LogoutResult>, String, usize, bool);

/// Indexed rows retain this entry point for mechanic assertions. Send one request.
pub(super) async fn logout_retrying_busy(
    client: &mut DevClientSession,
) -> TestResult<MechanicLogoutReport> {
    mechanic_logout_once(async || Ok(client.session_mut().logout().await?)).await
}

/// Logout of a session that only provisions its character: a transient Busy reply is no verdict
/// on the row, so it is repeated within the fixture bound. The final reply must be Accepted.
pub(super) async fn seed_logout(client: &mut DevClientSession) -> TestResult {
    let (result, reply, attempts, timeout) = super::fixture_logout_retrying_busy(client).await?;
    if result != Some(LogoutResult::Accepted) {
        return Err(format!(
            "seed logout refused: {reply}; attempts={attempts}; busy_timed_out={timeout}"
        )
        .into());
    }
    Ok(())
}

/// Assert the first logout, read the release once, and finish the TLS exchange.
pub(super) async fn asserted_logout(
    client: &mut DevClientSession,
    url: &str,
) -> TestResult<MechanicLogoutReport> {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(url).await?;
    asserted_logout_on(client, &mut database).await
}

pub(super) async fn asserted_logout_on(
    client: &mut DevClientSession,
    database: &mut sqlx::PgConnection,
) -> TestResult<MechanicLogoutReport> {
    asserted_logout_on_with(client.session_mut(), database, async |_| Ok(())).await
}

/// [`asserted_logout`] for a row that drives the native session directly.
pub(super) async fn asserted_session_logout(
    session: &mut oteryn_dev_client::native_session::Session<
        impl oteryn_dev_client::native_session::SessionStream,
    >,
    url: &str,
) -> TestResult<MechanicLogoutReport> {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(url).await?;
    asserted_logout_on_with(session, &mut database, async |_| Ok(())).await
}

/// [`asserted_logout`] with a row check of the committed state before the TLS close.
pub(super) async fn asserted_logout_with(
    client: &mut DevClientSession,
    url: &str,
    verify_commit: impl AsyncFnOnce(LogoutOutcome) -> TestResult,
) -> TestResult<MechanicLogoutReport> {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(url).await?;
    asserted_logout_on_with(client.session_mut(), &mut database, verify_commit).await
}

/// Logout through a replayed session: an accepted reply, then a clean TLS close.
pub(super) async fn asserted_replay_logout(session: &mut ReplaySession<'_, '_>) -> TestResult {
    let outcome = assert_logout_reply(session).await?;
    session.drain_through_logout(outcome).await?;
    Ok(())
}

async fn assert_logout_reply<S: oteryn_dev_client::native_session::SessionStream>(
    session: &mut oteryn_dev_client::native_session::Session<S>,
) -> TestResult<LogoutOutcome> {
    let outcome = session.logout().await?;
    let duplicates = session.take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(format!("duplicate outcomes through logout: {duplicates:?}").into());
    }
    if outcome.status != CommandStatus::Accepted || outcome.result != Some(LogoutResult::Accepted) {
        return Err(format!("asserted logout refused: {outcome:?}").into());
    }
    Ok(outcome)
}

#[cfg(test)]
async fn asserted_logout_on_with(
    client: &mut oteryn_dev_client::native_session::Session<
        impl oteryn_dev_client::native_session::SessionStream,
    >,
    database: &mut sqlx::PgConnection,
    verify_commit: impl AsyncFnOnce(LogoutOutcome) -> TestResult,
) -> TestResult<MechanicLogoutReport> {
    let session = client.join_snapshot().game_session_id;
    // Entering or leaving a house gives the character a new game session on the same connection.
    let held: Option<String> = sqlx::query_scalar(
        "SELECT g.holder_game_session_id::text
           FROM game_durability_reconnect_sessions s
           JOIN game_durability_admission_character_guards g USING (character_id)
          WHERE s.game_session_id=encode($1,'hex')::uuid",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_optional(&mut *database)
    .await?
    .flatten();
    let held = held.unwrap_or_else(|| super::uuid_text(session.as_bytes()));
    // A house entry may already have opened an epoch; the logout itself must not add one.
    let epoch: Option<i64> = sqlx::query_scalar(
        "SELECT control_loss_epoch::bigint FROM game_durability_reconnect_sessions
          WHERE game_session_id=$1::text::uuid",
    )
    .bind(&held)
    .fetch_optional(&mut *database)
    .await?
    .flatten();
    mechanic_logout_once(async || {
        let outcome = assert_logout_reply(client).await?;
        let released: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions
             WHERE game_session_id=$1::text::uuid AND session_state=3
               AND current_transport_ref IS NULL
               AND control_loss_epoch::bigint IS NOT DISTINCT FROM $2)",
        )
        .bind(&held)
        .bind(epoch)
        .fetch_one(database)
        .await?;
        require_logout_commit(Some(released))
            .map_err(|error| format!("{error}: session={held} {outcome:?}"))?;
        verify_commit(outcome).await?;
        client.drain_through_logout(outcome).await?;
        super::evidence(&format!("ASSERTED_LOGOUT session={session:?} command_id={} server_sequence={} tls=close_notify release=observed", outcome.command_id, outcome.result_server_sequence));
        if let Some(path) = std::env::var_os("NODE_BOOT_ASSERTED_LOGOUT_LOG").filter(|path| !path.is_empty()) {
            use tokio::io::AsyncBufReadExt;
            let mut lines = tokio::io::BufReader::new(tokio::fs::File::open(path).await?).lines();
            let session = held;
            while let Some(line) = lines.next_line().await? {
                if let Some(trace) = logout_recovery_trace(&line, &session) {
                    super::evidence(&format!("ASSERTED_LOGOUT_RECOVERY event=logout_fence_recovered session={session} trace={trace}"));
                    break;
                }
            }
        }
        Ok(outcome)
    }).await
}

pub(super) fn require_logout_commit(terminal_without_loss: Option<bool>) -> TestResult {
    if terminal_without_loss != Some(true) {
        return Err("Accepted logout without a terminal session free of control loss".into());
    }
    Ok(())
}

#[cfg(test)]
fn logout_recovery_trace<'a>(line: &'a str, session: &str) -> Option<&'a str> {
    let fields = || line.split(|ch: char| ch.is_ascii_whitespace() || ch == '"');
    if !fields().any(|word| word == "event=logout_fence_recovered")
        || !fields().any(|word| {
            word.strip_prefix("session=")
                .or_else(|| word.strip_prefix("game_session_id="))
                == Some(session)
        })
    {
        return None;
    }
    fields().find_map(|word| {
        word.strip_prefix("trace=").filter(|trace| {
            !trace.is_empty()
                && trace
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
        })
    })
}

async fn mechanic_logout_once(
    send: impl AsyncFnOnce() -> TestResult<LogoutOutcome>,
) -> TestResult<MechanicLogoutReport> {
    let outcome = send().await?;
    let detail = format!("{outcome:?}");
    if outcome.result == Some(LogoutResult::Busy) {
        return Err(format!("mechanic logout refused Busy on first attempt: {detail}").into());
    }
    Ok((outcome.result, detail, 1, false))
}

/// A raw command result and the row's independent observation of collateral state.
#[allow(dead_code)] // Row migrations are separate from the shared harness lane.
pub(in crate::qualification) struct RetryAttempt {
    pub frame: Vec<u8>,
    pub state_unchanged: bool,
    pub server_ts: u64,
}

/// The sender must use the supplied command ID. The returned attempts are in wire order.
#[allow(dead_code)] // Row migrations are separate from the shared harness lane.
pub(in crate::qualification) async fn retry_busy(
    step: &str,
    command_type: u32,
    first_command_id: u64,
    send: impl AsyncFnMut(u64) -> TestResult<RetryAttempt>,
) -> TestResult<Vec<RetryAttempt>> {
    retry_busy_observed(step, command_type, first_command_id, send, |line| {
        println!("{line}")
    })
    .await
}

async fn retry_busy_observed(
    step: &str,
    command_type: u32,
    first_command_id: u64,
    mut send: impl AsyncFnMut(u64) -> TestResult<RetryAttempt>,
    mut log: impl FnMut(&str),
) -> TestResult<Vec<RetryAttempt>> {
    const MAX_ATTEMPTS: usize = 5;
    let mut attempts = Vec::with_capacity(MAX_ATTEMPTS);
    let mut command_id = first_command_id;
    if command_id == 0 {
        return Err("busy retry requires a nonzero command ID".into());
    }
    loop {
        let attempt = send(command_id).await?;
        let envelope = decode_wire_envelope(&attempt.frame)?;
        envelope.validate(Direction::ServerToClient, true)?;
        if envelope.message_type() != MessageType::CommandResult {
            return Err("busy retry expected a command result frame".into());
        }
        let result = decode_command_result(envelope.payload())?;
        if result.command_id != command_id {
            return Err(format!(
                "busy retry expected command {command_id}, got {}",
                result.command_id
            )
            .into());
        }
        if result.status != CommandStatus::Accepted {
            log(&format!(
                "RETRY step={step} attempt={} command_id={command_id} server_sequence={} server_ts={} refusal={result:?}",
                attempts.len() + 1,
                envelope.server_sequence(),
                attempt.server_ts,
            ));
        }
        let retry = command_type != oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT
            && super::character_prep::is_busy_refusal(result.status, result.payload)
            && attempt.state_unchanged;
        attempts.push(attempt);
        if !retry || attempts.len() == MAX_ATTEMPTS {
            return Ok(attempts);
        }
        command_id = command_id
            .checked_add(1)
            .ok_or("busy retry command ID exhausted")?;
    }
}

/// A stationary Blocked step can detour only around an identified live occupant.
pub(super) fn route_occupant(
    stationary: bool,
    occupants: impl IntoIterator<Item = EntityRef>,
) -> TestResult<EntityRef> {
    if !stationary {
        return Err("Blocked route step changed actor position".into());
    }
    occupants
        .into_iter()
        .next()
        .ok_or_else(|| "Blocked route tile has no visible occupant".into())
}

pub(super) fn is_custody_domain(domain: u32) -> bool {
    matches!(
        domain,
        STATE_DOMAIN_CHARACTER_INVENTORY
            | STATE_DOMAIN_CONTAINER_VIEWS
            | STATE_DOMAIN_OPEN_CONTAINER
            | STATE_DOMAIN_QUEST_LOG
    )
}

/// A publication the row explicitly permits once in the logout tail.
// Row migrations are separate from the shared harness lane.
#[allow(dead_code)]
pub(in crate::qualification) struct AllowedDelta<'a> {
    pub domain: u32,
    pub delta_type: u32,
    pub payload: &'a [u8],
}

/// A committed weight change with a wire sequence barrier.
#[allow(dead_code)] // Row migrations are separate from the shared harness lane.
pub(in crate::qualification) struct CapacityChange {
    after_sequence: u64,
    weight_delta: i64,
    capacity_delta: i64,
    command_id: Option<u64>,
}

#[allow(dead_code)] // Row migrations are separate from the shared harness lane.
impl CapacityChange {
    pub(in crate::qualification) fn from_command(
        frame: &[u8],
        command_id: u64,
        weight_delta: i64,
    ) -> TestResult<Self> {
        let envelope = decode_wire_envelope(frame)?;
        envelope.validate(Direction::ServerToClient, true)?;
        if envelope.message_type() != MessageType::CommandResult {
            return Err("capacity effect requires a command result".into());
        }
        let result = decode_command_result(envelope.payload())?;
        if result.status != CommandStatus::Accepted || result.command_id != command_id {
            return Err(format!(
                "capacity effect requires the accepted command {command_id}: {result:?}"
            )
            .into());
        }
        Ok(Self {
            after_sequence: envelope.server_sequence(),
            weight_delta,
            capacity_delta: 0,
            command_id: Some(command_id),
        })
    }

    pub(in crate::qualification) fn from_gated_command(
        reply: &oteryn_dev_client::native_session::GatedCommandResult,
        command_id: u64,
        weight_delta: i64,
    ) -> TestResult<Self> {
        if reply.status != CommandStatus::Accepted || reply.command_id != command_id {
            return Err(format!(
                "capacity effect requires the accepted command {command_id}: {reply:?}"
            )
            .into());
        }
        Ok(Self {
            after_sequence: reply.server_sequence,
            weight_delta,
            capacity_delta: 0,
            command_id: Some(command_id),
        })
    }

    /// An observed game event that requires an exact level transition.
    pub(in crate::qualification) fn from_level_change(
        after_sequence: u64,
        capacity_delta: i64,
    ) -> Self {
        Self {
            after_sequence,
            weight_delta: 0,
            capacity_delta,
            command_id: None,
        }
    }

    pub(in crate::qualification) fn from_fixture(
        name: &str,
        after_sequence: u64,
        weight_delta: i64,
    ) -> TestResult<Self> {
        if name.trim().is_empty() {
            return Err("capacity fixture requires an evidence label".into());
        }
        super::evidence(&format!(
            "FIXTURE capacity name={name:?} after_sequence={after_sequence} weight_delta={weight_delta}"
        ));
        Ok(Self {
            after_sequence,
            weight_delta,
            capacity_delta: 0,
            command_id: None,
        })
    }
}

/// Checks capacity sidecars in wire order from admission through logout.
#[allow(dead_code)] // Row migrations are separate from the shared harness lane.
pub(in crate::qualification) struct CapacityAssertions {
    fields: EntityFields,
    committed_at_admission: InventoryCapacity,
    last: Option<InventoryCapacity>,
    carried: u64,
    initial_sequence: u64,
}

#[allow(dead_code)] // Row migrations are separate from the shared harness lane.
impl CapacityAssertions {
    pub(in crate::qualification) fn new(
        selected_capabilities: &[u32],
        committed_at_admission: InventoryCapacity,
        carried: u64,
        initial_sequence: u64,
    ) -> TestResult<Self> {
        if InventoryCapacity::from_carried(u64::from(committed_at_admission.capacity), carried)
            != Some(committed_at_admission)
        {
            return Err("admission capacity disagrees with committed weight".into());
        }
        Ok(Self {
            fields: EntityFields::selected(selected_capabilities),
            committed_at_admission,
            last: None,
            carried,
            initial_sequence,
        })
    }

    pub(super) fn capacity_baseline(
        selected_capabilities: &[u32],
        committed: InventoryCapacity,
        initial_sequence: u64,
    ) -> TestResult<Self> {
        let carried = committed
            .capacity
            .checked_sub(committed.free)
            .ok_or("committed free capacity exceeds total capacity")?;
        Self::new(
            selected_capabilities,
            committed,
            u64::from(carried),
            initial_sequence,
        )
    }

    /// The row supplies the committed result of an asserted command as a
    /// one-use explanation. It cannot explain the admission publication.
    pub(in crate::qualification) fn observe_delta(
        &mut self,
        delta: StateDeltaView<'_>,
        sequence: u64,
        expected_change: &mut Option<CapacityChange>,
    ) -> TestResult<()> {
        if delta.domain_id != STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY
            || delta.delta_type != DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2
        {
            return Ok(());
        }
        let (_, _, sidecar) =
            decode_world_spatial_entities_delta_with_sidecar(delta.payload, self.fields).map_err(
                |error| format!("invalid spatial delta while checking capacity: {error:?}"),
            )?;
        let Some(DeltaSidecar::InventoryCapacity(current)) = sidecar else {
            return Ok(());
        };
        self.observe_capacity(current, sequence, expected_change)
    }

    pub(in crate::qualification) fn require_publication(&self) -> TestResult {
        self.last.ok_or("missing admission capacity publication")?;
        Ok(())
    }

    pub(in crate::qualification) fn require_admission_publication(&self) -> TestResult<()> {
        if !self.fields.inventory_capacity || self.last.is_none() {
            return Err("missing negotiated admission capacity frame".into());
        }
        Ok(())
    }

    pub(in crate::qualification) fn observe_capacity(
        &mut self,
        current: InventoryCapacity,
        sequence: u64,
        expected_change: &mut Option<CapacityChange>,
    ) -> TestResult<()> {
        match self.last {
            None => {
                if current != self.committed_at_admission || sequence != self.initial_sequence {
                    return Err(format!(
                        "first capacity frame {current:?} at {sequence} differs from committed admission capacity {:?} at {}",
                        self.committed_at_admission, self.initial_sequence
                    ).into());
                }
            }
            Some(previous)
                if current != previous
                    || expected_change
                        .as_ref()
                        .is_some_and(|change| change.after_sequence < sequence) =>
            {
                let change = expected_change
                    .as_ref()
                    .filter(|change| change.after_sequence < sequence)
                    .ok_or_else(|| {
                        format!(
                            "unexplained capacity change {previous:?} -> {current:?} at {sequence}"
                        )
                    })?;
                let carried = self
                    .carried
                    .checked_add_signed(change.weight_delta)
                    .ok_or("capacity weight delta overflow")?;
                let capacity = u64::from(previous.capacity)
                    .checked_add_signed(change.capacity_delta)
                    .ok_or("capacity level delta overflow")?;
                let expected = InventoryCapacity::from_carried(capacity, carried)
                    .ok_or("capacity expected value out of range")?;
                if current != expected {
                    return Err(format!("capacity command={:?} after_sequence={} expected {expected:?}, got {current:?}", change.command_id, change.after_sequence).into());
                }
                self.carried = carried;
                *expected_change = None;
            }
            _ => {}
        }
        self.last = Some(current);
        Ok(())
    }
}

/// After the asserted reply and after sending LOGOUT, reads from the raw row
/// transport through the accepted reply for `logout_command_id`. The returned
/// frame bodies are in wire order, including unsequenced control frames.
/// Quest publications are carried by the quest-log domain. A late command
/// result, including an NPC or quest command's receipt, fails correlation.
// Row migrations are separate from the shared harness lane.
#[allow(dead_code)]
pub(in crate::qualification) async fn drain_through_logout(
    stream: &mut (impl AsyncRead + Unpin),
    logout_command_id: u64,
    allow: &[AllowedDelta<'_>],
    capacity: &mut CapacityAssertions,
    mut expected_capacity_change: Option<CapacityChange>,
) -> TestResult<Vec<Vec<u8>>> {
    tokio::time::timeout(Duration::from_secs(10), async {
        let mut frames = Vec::new();
        let mut used = vec![false; allow.len()];
        let mut generation = None;
        let mut last_sequence = None;
        loop {
            let frame = match read_frame(stream).await {
                Err(SessionError::Io(error))
                    if error.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    return Err("logout reply was not received before EOF".into());
                }
                result => result?,
            };
            let envelope = decode_wire_envelope(&frame)?;
            envelope.validate(Direction::ServerToClient, true)?;
            let current_generation = envelope.connection_generation();
            if *generation.get_or_insert(current_generation) != current_generation {
                return Err("connection generation changed before logout reply".into());
            }
            let sequence = envelope.server_sequence();
            if sequence != 0 {
                if last_sequence.is_some_and(|last| sequence - 1 != last) {
                    return Err(format!(
                        "nonconsecutive server sequence {sequence} while draining logout"
                    )
                    .into());
                }
                last_sequence = Some(sequence);
            }

            match envelope.message_type() {
                MessageType::CommandResult => {
                    let result = decode_command_result(envelope.payload())?;
                    if result.command_id != logout_command_id {
                        return Err(format!("late command reply for {}", result.command_id).into());
                    }
                    if result.status != CommandStatus::Accepted
                        || decode_logout_result(result.payload) != Ok(LogoutResult::Accepted)
                    {
                        return Err("logout was not accepted".into());
                    }
                    if capacity.fields.inventory_capacity && capacity.last.is_none() {
                        return Err("missing admission capacity frame before logout".into());
                    }
                    frames.push(frame);
                    return Ok(frames);
                }
                MessageType::StateDelta => {
                    let delta = decode_state_delta(envelope.payload())?;
                    capacity.observe_delta(delta, sequence, &mut expected_capacity_change)?;
                    match delta.domain_id {
                        STATE_DOMAIN_NPC_CONVERSATION | STATE_DOMAIN_NPC_TRADE_WINDOW => {
                            return Err(
                                format!("late NPC reply in domain {}", delta.domain_id).into()
                            );
                        }
                        STATE_DOMAIN_CHARACTER_INVENTORY
                        | STATE_DOMAIN_CONTAINER_VIEWS
                        | STATE_DOMAIN_OPEN_CONTAINER
                        | STATE_DOMAIN_QUEST_LOG => {
                            let Some(index) = allow.iter().position(|expected| {
                                expected.domain == delta.domain_id
                                    && expected.delta_type == delta.delta_type
                                    && expected.payload == delta.payload
                            }) else {
                                return Err(format!(
                                    "unexpected delta in domain {}",
                                    delta.domain_id
                                )
                                .into());
                            };
                            if std::mem::replace(&mut used[index], true) {
                                return Err(format!(
                                    "duplicate delta in domain {}",
                                    delta.domain_id
                                )
                                .into());
                            }
                        }
                        _ => {}
                    }
                }
                MessageType::LivenessProbe => {}
                other => return Err(format!("unexpected {other:?} before logout reply").into()),
            }
            frames.push(frame);
        }
    })
    .await
    .map_err(|_| "logout reply was not received before the drain deadline")?
}

/// The next read after the accepted result must be clean EOF. Even a partial
/// frame is trailing data, so read a byte instead of treating a framing EOF as closure.
pub(super) async fn require_logout_eof(stream: &mut (impl AsyncRead + Unpin)) -> TestResult {
    let mut byte = [0];
    let count = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut byte))
        .await
        .map_err(|_| "transport did not close after accepted logout")??;
    if count != 0 {
        return Err("trailing bytes after accepted logout".into());
    }
    Ok(())
}

/// Looks up a named player, NPC or creature in the current visibility store or in the
/// entries from a specific snapshot or visibility delta.
// Row migrations are separate from the shared harness lane.
#[allow(dead_code)]
pub(in crate::qualification) fn exact_visible_actor<'a>(
    entries: impl IntoIterator<Item = &'a WorldSpatialEntity>,
    id: EntityRef,
    kind: EntityKind,
    name: &str,
) -> TestResult<&'a WorldSpatialEntity> {
    let mut matches = entries.into_iter().filter(|entry| {
        entry.entity == id
            && entry.kind == kind
            && entry
                .display_name
                .as_ref()
                .and_then(|display| display.as_str().ok())
                == Some(name)
    });
    let entry = matches
        .next()
        .ok_or_else(|| format!("actor {id:?} named {name:?} is absent"))?;
    if matches.next().is_some() {
        return Err(format!("actor {id:?} named {name:?} appears more than once").into());
    }
    Ok(entry)
}

#[cfg(test)]
mod tests;

/// Correlation for one asserted hit in a live capture. EntityRef includes the incarnation.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::qualification) struct DamageKey {
    pub target: EntityRef,
    pub command_id: Option<std::num::NonZeroU64>,
    pub server_sequence: u64,
}

/// Exact integer HP values as reported by the authoritative source.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::qualification) enum DamageValue {
    Hit(u64),
    Hp { before: u64, after: u64 },
}

/// One record decoded from the server hit/HP log or committed readback by the caller.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub(in crate::qualification) struct ServerDamageEvidence {
    pub key: DamageKey,
    pub value: DamageValue,
}

/// Require exactly one matching authoritative record. Pass the assertion's correlation
/// separately from evidence decoded from the server source.
#[allow(dead_code)]
pub(in crate::qualification) fn server_damage_oracle(
    key: DamageKey,
    asserted: DamageValue,
    evidence: &[ServerDamageEvidence],
) -> TestResult<()> {
    if key.server_sequence == 0 {
        return Err("damage evidence requires a nonzero server sequence".into());
    }
    let mut matching = evidence.iter().filter(|record| record.key == key);
    let record = matching
        .next()
        .ok_or_else(|| format!("missing authoritative damage evidence for {key:?}"))?;
    if matching.next().is_some() {
        return Err(format!("ambiguous authoritative damage evidence for {key:?}").into());
    }
    if record.value != asserted {
        return Err(format!(
            "damage evidence mismatch for {key:?}: asserted {asserted:?}, server {:?}",
            record.value
        )
        .into());
    }
    Ok(())
}

#[allow(dead_code)]
pub(in crate::qualification) type ReplaySession<'a, 'wire> =
    oteryn_dev_client::native_session::Session<
        tokio::io::Join<&'a mut &'wire [u8], &'a mut Vec<u8>>,
    >;

/// Admit over the captured wire bytes using the production decoder and Session. The row
/// supplies the shipped UI driver and its rendered result. Use original capture admission
/// parameters and exclude the sensitive ClientBootstrap bytes from `expected_commands`.
#[allow(dead_code)]
pub(in crate::qualification) async fn replay_production_path<R>(
    server_wire: &[u8],
    expected_commands: &[u8],
    admission: oteryn_dev_client::native_session::Admission<'_>,
    drive_ui: impl AsyncFnOnce(&mut ReplaySession<'_, '_>) -> TestResult<R>,
) -> TestResult<R> {
    if server_wire.is_empty() || expected_commands.is_empty() {
        return Err("production replay requires captured server frames and client commands".into());
    }
    let mut unread = server_wire;
    let mut outgoing = Vec::new();
    let rendered = {
        let transport = tokio::io::join(&mut unread, &mut outgoing);
        let mut session =
            oteryn_dev_client::native_session::Session::admit(transport, admission).await?;
        drive_ui(&mut session).await?
    };
    if !unread.is_empty() {
        return Err(format!(
            "production replay left {} unread server bytes",
            unread.len()
        )
        .into());
    }
    let mut sent = outgoing.as_slice();
    read_frame(&mut sent).await?; // Session's ClientBootstrap.
    if sent != expected_commands {
        return Err("production replay client commands differ from the capture".into());
    }
    Ok(rendered)
}

/// Send one route step and require its accepted spatial publication at the planned tile.
pub(super) async fn route_step_expected(
    client: &mut DevClientSession,
    direction: super::StepDirection,
    expected: super::TilePos,
) -> TestResult<()> {
    let from = super::tile(client.world_spatial().actor_position)?;
    let wait = route_step_observed(client, direction, from, expected)
        .await?
        .step_wait_ms;
    super::verdict::Harness::global().progress("asserted route step");
    if wait != 0 {
        client
            .service_liveness(Duration::from_millis(u64::from(wait)))
            .await?;
    }
    Ok(())
}

/// Observe the first reply for a planned route step. The exact route cannot detour.
pub(super) async fn route_step(
    client: &mut DevClientSession,
    world: &super::BundleWorld,
    direction: StepDirection,
) -> TestResult<u32> {
    let from = super::tile(client.world_spatial().actor_position)?;
    let expected =
        super::destination(world, from, direction).ok_or("planned step has no landing")?;
    Ok(route_step_observed(client, direction, from, expected)
        .await?
        .step_wait_ms)
}

pub(super) async fn route_step_observed(
    client: &mut DevClientSession,
    direction: StepDirection,
    from: super::TilePos,
    expected: super::TilePos,
) -> TestResult<oteryn_dev_client::native_session::StepOutcome> {
    let outcome = client.step(direction).await?;
    let observed = super::tile(client.world_spatial().actor_position)?;
    if outcome.status == CommandStatus::Accepted
        && outcome.disposition == StepDisposition::Moved
        && outcome.world_spatial_delta.is_some()
        && observed == expected
    {
        return Ok(outcome);
    }
    super::evidence(&format!(
        "ROUTE_STEP from={from:?} expected={expected:?} observed={observed:?} reply={outcome:?}"
    ));
    if outcome.disposition == StepDisposition::Blocked {
        let entities = client
            .world_entities()
            .ok_or("blocked step has no entity view")?;
        let occupants = entities.iter().filter(|entity| {
            &entity.entity.identity != entities.own_identity()
                && matches!(
                    entity.kind,
                    EntityKind::Creature | EntityKind::Npc | EntityKind::Player
                )
                && super::tile(entity.position).ok() == Some(expected)
        });
        let occupant = route_occupant(observed == from, occupants.map(|entity| entity.entity))?;
        return Err(format!("planned step blocked by {occupant:?} at {expected:?}").into());
    }
    Err(format!(
        "first planned step {direction:?} from={from:?} did not land at {expected:?}: {outcome:?}"
    )
    .into())
}

pub(in crate::qualification) async fn drain_through_logout_with_capacity(
    stream: &mut (impl AsyncRead + Unpin),
    logout_command_id: u64,
    allow: &[AllowedDelta<'_>],
    capacity: &mut CapacityAssertions,
    change: Option<CapacityChange>,
) -> TestResult<Vec<Vec<u8>>> {
    drain_through_logout(stream, logout_command_id, allow, capacity, change).await
}

/// A C12 combat-only logout tail must not mutate inventory or NPC state.
pub(super) fn reject_logout_collateral(events: &[oteryn_dev_client::SessionEvent]) -> TestResult {
    for event in events {
        if matches!(
            event.domain_id(),
            STATE_DOMAIN_CHARACTER_INVENTORY
                | STATE_DOMAIN_CONTAINER_VIEWS
                | STATE_DOMAIN_OPEN_CONTAINER
                | STATE_DOMAIN_NPC_CONVERSATION
                | STATE_DOMAIN_NPC_TRADE_WINDOW
        ) {
            return Err(format!("unexpected publication before accepted logout: {event:?}").into());
        }
    }
    Ok(())
}

/// Compute the no-change capacity baseline from the committed character's item
/// records. This checks publication of the configured inventory; it does not
/// use a previously emitted capacity sidecar as its expected value.
pub(super) async fn capacity_baseline(
    character: [u8; 16],
    database: &mut sqlx::PgConnection,
    client: &DevClientSession,
    items: &[serde_json::Value],
) -> TestResult<CapacityAssertions> {
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, b.vocation FROM game_character_progression_state p
         JOIN game_character_build_state b USING (character_id) WHERE p.character_id=$1::uuid",
    )
    .bind(super::uuid_text(&character))
    .fetch_one(database)
    .await?;
    // Global Capacity: a Sorcerer gains 10 oz/level. The Newhaven profile
    // starts at 600 oz for a vocational character.
    let per_level = match vocation.as_str() {
        "sorcerer" | "druid" => 1_000,
        "paladin" => 2_000,
        "knight" | "monk" => 2_500,
        _ => {
            return Err(
                format!("expected a vocational fixture, got {vocation} at level {level}").into(),
            );
        }
    };
    let gains = u64::try_from(level)?
        .checked_sub(1)
        .ok_or("invalid fixture level")?;
    let total = 60_000 + gains * per_level;
    let manifest = std::path::PathBuf::from(super::required("NODE_BOOT_SPELL_MANIFEST")?);
    let root = manifest.parent().ok_or("manifest lacks a parent")?;
    let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(&manifest)?)?;
    let profiles = [
        "item_profiles",
        "starting_loadout_item_profiles",
        "item_profile_updates",
    ]
    .into_iter()
    .filter_map(|field| manifest[field]["path"].as_str())
    .map(|path| -> TestResult<serde_json::Value> {
        Ok(serde_json::from_slice(&std::fs::read(root.join(path))?)?)
    })
    .collect::<TestResult<Vec<_>>>()?;
    let mut carried = 0_u64;
    for item in items {
        let stored = &item[0];
        let key = stored["definition_production_key"]
            .as_str()
            .ok_or("item key absent")?;
        let revision = stored["definition_revision_ref"]
            .as_str()
            .ok_or("item revision absent")?;
        let quantity = stored["quantity"].as_u64().ok_or("item quantity absent")?;
        let weight = profiles
            .iter()
            .rev()
            .filter_map(|profile| profile["records"].as_array())
            .flatten()
            .find(|record| {
                record["production_definition"]["production_key"].as_str() == Some(key)
                    && record["production_definition"]["revision_ref"].as_str() == Some(revision)
            })
            .and_then(|record| record["semantics"]["physical"]["value"]["weight"]["value"].as_u64())
            .ok_or_else(|| format!("committed item has no configured weight: {key} {revision}"))?;
        carried = carried
            .checked_add(weight.checked_mul(quantity).ok_or("weight overflow")?)
            .ok_or("total weight overflow")?;
    }
    let baseline =
        InventoryCapacity::from_carried(total, carried).ok_or("invalid committed capacity")?;
    CapacityAssertions::new(
        client.selected_capabilities(),
        baseline,
        carried,
        client
            .last_server_sequence()
            .checked_add(1)
            .ok_or("exhausted server sequence")?,
    )
}
/// Check the first reply to an exact route step. A refusal always ends the route.
pub(super) fn route_step_reply(
    reply: &oteryn_dev_client::native_session::StepOutcome,
    from: crate::map::overlay::TilePos,
    expected: crate::map::overlay::TilePos,
    actual: crate::map::overlay::TilePos,
    occupants: impl FnOnce() -> TestResult<Vec<EntityRef>>,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::StepDisposition;
    if reply.disposition == StepDisposition::Blocked {
        let occupant = occupants().and_then(|entities| route_occupant(actual == from, entities));
        return Err(format!(
            "STEP refused from={from:?} expected={expected:?} actual={actual:?} occupant={occupant:?} reply={reply:?}"
        ).into());
    }
    if reply.status != CommandStatus::Accepted
        || reply.disposition != StepDisposition::Moved
        || reply.world_spatial_delta.is_none()
        || actual != expected
        || actual == from
    {
        return Err(format!(
            "STEP from={from:?} expected={expected:?} actual={actual:?} reply={reply:?}"
        )
        .into());
    }
    Ok(())
}
