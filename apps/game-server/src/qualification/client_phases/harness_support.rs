//! Shared assertions for indexed qualification rows.

use super::TestResult;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::native_session::{LogoutOutcome, SessionError, read_frame};
use oteryn_protocol_oteryn::achievement_notices::STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES;
use oteryn_protocol_oteryn::activity_scope::STATE_DOMAIN_ACTIVITY_SCOPE;
use oteryn_protocol_oteryn::container_tree::STATE_DOMAIN_CONTAINER_VIEWS;
use oteryn_protocol_oteryn::inventory_capacity::{
    CAPABILITY_INVENTORY_CAPACITY_V1, InventoryCapacity,
};
use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
use oteryn_protocol_oteryn::item_view::{
    STATE_DOMAIN_CHARACTER_INVENTORY, STATE_DOMAIN_OPEN_CONTAINER,
};
use oteryn_protocol_oteryn::logout::{LogoutResult, decode_logout_result};
use oteryn_protocol_oteryn::npc_service::{
    STATE_DOMAIN_NPC_CONVERSATION, STATE_DOMAIN_NPC_TRADE_WINDOW,
};
use oteryn_protocol_oteryn::quest_log::STATE_DOMAIN_QUEST_LOG;
use oteryn_protocol_oteryn::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY;
use oteryn_protocol_oteryn::world_spatial_entities::{
    DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, DeltaSidecar, EntityFields, EntityKind, EntityRef,
    WorldSpatialEntity, decode_world_spatial_entities_delta_with_sidecar,
};
use oteryn_protocol_oteryn::{
    CommandStatus, Direction, MessageType, StateDeltaView, decode_command_result,
    decode_state_delta, decode_wire_envelope,
};
use std::time::Duration;
use tokio::io::AsyncRead;

type MechanicLogoutReport = (Option<LogoutResult>, String, usize, bool);

/// Indexed rows retain this entry point for mechanic assertions. Send one request.
pub(super) async fn logout_retrying_busy(
    client: &mut DevClientSession,
) -> TestResult<MechanicLogoutReport> {
    mechanic_logout_once(async || Ok(client.session_mut().logout().await?)).await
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
    let session = client.join_snapshot().game_session_id;
    mechanic_logout_once(async || {
        let outcome = client.session_mut().logout().await?;
        let duplicates = client.session_mut().take_duplicate_outcomes();
        if !duplicates.is_empty() {
            return Err(format!("duplicate outcomes through logout: {duplicates:?}").into());
        }
        if outcome.status != CommandStatus::Accepted || outcome.result != Some(LogoutResult::Accepted) {
            return Err(format!("asserted logout refused: {outcome:?}").into());
        }
        let released: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions
             WHERE game_session_id=encode($1,'hex')::uuid AND session_state=3
               AND current_transport_ref IS NULL)",
        )
        .bind(session.as_bytes().as_slice())
        .fetch_one(database)
        .await?;
        if !released {
            return Err(format!("release absent at Accepted logout: session={session:?} {outcome:?}").into());
        }
        client.session_mut().drain_through_logout(outcome).await?;
        super::evidence(&format!("ASSERTED_LOGOUT session={session:?} command_id={} server_sequence={} tls=close_notify release=observed", outcome.command_id, outcome.result_server_sequence));
        if let Some(path) = std::env::var_os("NODE_BOOT_ASSERTED_LOGOUT_LOG").filter(|path| !path.is_empty()) {
            use tokio::io::AsyncBufReadExt;
            let mut lines = tokio::io::BufReader::new(tokio::fs::File::open(path).await?).lines();
            let session = super::uuid_text(session.as_bytes());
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
            && result.status == CommandStatus::Rejected
            && result.payload == oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL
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
            command_id: Some(command_id),
        })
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
                let expected =
                    InventoryCapacity::from_carried(u64::from(previous.capacity), carried)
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

/// Looks up an NPC or creature in the current visibility store or in the
/// entries from a specific snapshot or visibility delta.
// Row migrations are separate from the shared harness lane.
#[allow(dead_code)]
pub(in crate::qualification) fn exact_visible_actor<'a>(
    entries: impl IntoIterator<Item = &'a WorldSpatialEntity>,
    id: EntityRef,
    name: &str,
) -> TestResult<&'a WorldSpatialEntity> {
    let mut matches = entries.into_iter().filter(|entry| {
        entry.entity == id
            && matches!(entry.kind, EntityKind::Npc | EntityKind::Creature)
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
    pub command_id: u64,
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
    if key.command_id == 0 || key.server_sequence == 0 {
        return Err("damage evidence requires a nonzero command ID and sequence".into());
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
//! Shared assertions for indexed qualification rows.

use super::TestResult;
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
    STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, StepDirection, StepDisposition,
};
use oteryn_protocol_oteryn::world_spatial_entities::{
    DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, DeltaSidecar, EntityFields, EntityKind, EntityRef,
    WorldSpatialEntity, decode_world_spatial_entities_delta_with_sidecar,
};
use oteryn_protocol_oteryn::{
    CommandStatus, Direction, MessageType, StateDeltaView, decode_command_result,
    decode_state_delta, decode_wire_envelope,
};
use std::time::Duration;
use tokio::io::AsyncRead;

type MechanicLogoutReport = (Option<LogoutResult>, String, usize, bool);

/// Indexed rows retain this entry point for mechanic assertions. Send one request.
pub(super) async fn logout_retrying_busy(
    client: &mut DevClientSession,
) -> TestResult<MechanicLogoutReport> {
    mechanic_logout_once(async || Ok(client.session_mut().logout().await?)).await
}

/// Assert the first logout, read the release once, and finish the TLS exchange.
pub(super) async fn asserted_logout(
    client: &mut DevClientSession,
    url: &str,
) -> TestResult<MechanicLogoutReport> {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(url).await?;
    let session = client.join_snapshot().game_session_id;
    mechanic_logout_once(async || {
        let outcome = client.session_mut().logout().await?;
        let duplicates = client.session_mut().take_duplicate_outcomes();
        if !duplicates.is_empty() {
            return Err(format!("duplicate outcomes through logout: {duplicates:?}").into());
        }
        if outcome.status != CommandStatus::Accepted || outcome.result != Some(LogoutResult::Accepted) {
            return Err(format!("asserted logout refused: {outcome:?}").into());
        }
        let released: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions
             WHERE game_session_id=encode($1,'hex')::uuid AND session_state=3
               AND current_transport_ref IS NULL)",
        )
        .bind(session.as_bytes().as_slice())
        .fetch_one(&mut database)
        .await?;
        if !released {
            return Err(format!("release absent at Accepted logout: session={session:?} {outcome:?}").into());
        }
        client.session_mut().drain_through_logout(outcome).await?;
        super::evidence(&format!("ASSERTED_LOGOUT session={session:?} command_id={} server_sequence={} tls=close_notify release=observed", outcome.command_id, outcome.result_server_sequence));
        if let Some(path) = std::env::var_os("NODE_BOOT_ASSERTED_LOGOUT_LOG").filter(|path| !path.is_empty()) {
            use tokio::io::AsyncBufReadExt;
            let mut lines = tokio::io::BufReader::new(tokio::fs::File::open(path).await?).lines();
            let session = super::uuid_text(session.as_bytes());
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
            && result.status == CommandStatus::Rejected
            && result.payload == oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL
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

/// Resolve the visible occupant of a refused, stationary step.
fn route_occupant(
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

/// Send one route step and require its accepted spatial publication at the planned tile.
pub(super) async fn route_step(
    client: &mut DevClientSession,
    direction: super::StepDirection,
    expected: super::TilePos,
) -> TestResult<()> {
    let from = super::tile(client.world_spatial().actor_position)?;
    let outcome = client.step(direction).await?;
    let actual = super::tile(client.world_spatial().actor_position)?;
    if outcome.disposition == super::StepDisposition::Blocked {
        let matching = client
            .world_entities()
            .into_iter()
            .flat_map(|entities| entities.others())
            .filter(|entity| super::tile(entity.position).ok() == Some(expected))
            .map(|entity| entity.entity);
        let occupant = route_occupant(actual == from, matching);
        return Err(format!(
            "first route step from={from:?} expected={expected:?} direction={direction:?} occupant={occupant:?}: {outcome:?}"
        ).into());
    }
    if outcome.status != CommandStatus::Accepted
        || outcome.disposition != super::StepDisposition::Moved
        || outcome.world_spatial_delta.is_none()
        || actual != expected
    {
        return Err(format!(
            "first route step from={from:?} expected={expected:?} actual={actual:?} direction={direction:?}: {outcome:?}"
        ).into());
    }
    super::verdict::Harness::global().progress("asserted route step");
    if outcome.step_wait_ms != 0 {
        client
            .service_liveness(Duration::from_millis(u64::from(outcome.step_wait_ms)))
            .await?;
    }
    Ok(())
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

/// Observe the first reply for a planned route step. The exact route cannot detour.
pub(super) async fn route_step(
    client: &mut DevClientSession,
    world: &super::BundleWorld,
    direction: StepDirection,
) -> TestResult<u32> {
    let from = super::tile(client.world_spatial().actor_position)?;
    let expected =
        super::destination(world, from, direction).ok_or("planned step has no landing")?;
    let outcome = client.step(direction).await?;
    let observed = super::tile(client.world_spatial().actor_position)?;
    if outcome.status == CommandStatus::Accepted
        && outcome.disposition == StepDisposition::Moved
        && outcome.world_spatial_delta.is_some()
        && observed == expected
    {
        return Ok(outcome.step_wait_ms);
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
            command_id: Some(command_id),
        })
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
                let expected =
                    InventoryCapacity::from_carried(u64::from(previous.capacity), carried)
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

/// A committed weight change with a wire sequence barrier.
#[allow(dead_code)] // Row migrations are separate from the shared harness lane.
pub(in crate::qualification) struct CapacityChange {
    after_sequence: u64,
    weight_delta: i64,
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
            command_id: Some(command_id),
        })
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
                let expected =
                    InventoryCapacity::from_carried(u64::from(previous.capacity), carried)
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
pub(in crate::qualification) async fn drain_through_logout_with_capacity(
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
                        | STATE_DOMAIN_QUEST_LOG
                        | STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES
                        | STATE_DOMAIN_ACTIVITY_SCOPE => {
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

/// Looks up an NPC or creature in the current visibility store or in the
/// entries from a specific snapshot or visibility delta.
// Row migrations are separate from the shared harness lane.
#[allow(dead_code)]
pub(in crate::qualification) fn exact_visible_actor<'a>(
    entries: impl IntoIterator<Item = &'a WorldSpatialEntity>,
    id: EntityRef,
    name: &str,
) -> TestResult<&'a WorldSpatialEntity> {
    let mut matches = entries.into_iter().filter(|entry| {
        entry.entity == id
            && matches!(entry.kind, EntityKind::Npc | EntityKind::Creature)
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

#[allow(dead_code)]
pub(in crate::qualification) async fn drain_through_logout(
    stream: &mut (impl AsyncRead + Unpin),
    logout_command_id: u64,
    allow: &[AllowedDelta<'_>],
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
                    frames.push(frame);
                    return Ok(frames);
                }
                MessageType::StateDelta => {
                    let delta = decode_state_delta(envelope.payload())?;
                    match delta.domain_id {
                        STATE_DOMAIN_NPC_CONVERSATION | STATE_DOMAIN_NPC_TRADE_WINDOW => {
                            return Err(
                                format!("late NPC reply in domain {}", delta.domain_id).into()
                            );
                        }
                        STATE_DOMAIN_CHARACTER_INVENTORY
                        | STATE_DOMAIN_CONTAINER_VIEWS
                        | STATE_DOMAIN_OPEN_CONTAINER
                        | STATE_DOMAIN_QUEST_LOG
                        | STATE_DOMAIN_ACCOUNT_ACHIEVEMENT_NOTICES
                        | STATE_DOMAIN_ACTIVITY_SCOPE => {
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

/// Correlation for one asserted hit in a live capture. EntityRef includes the incarnation.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::qualification) struct DamageKey {
    pub target: EntityRef,
    pub command_id: u64,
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
    if key.command_id == 0 || key.server_sequence == 0 {
        return Err("damage evidence requires a nonzero command ID and sequence".into());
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
