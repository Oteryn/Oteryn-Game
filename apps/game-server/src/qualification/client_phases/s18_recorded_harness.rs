//! Shared assertions for indexed qualification rows.

use super::TestResult;
use super::harness_support::ReplaySession;
use oteryn_dev_client::native_session::{LogoutOutcome, read_frame};
use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
use oteryn_protocol_oteryn::logout::LogoutResult;
use oteryn_protocol_oteryn::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY;
use oteryn_protocol_oteryn::world_spatial_entities::{
    DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, DeltaSidecar, EntityFields, EntityKind,
    decode_world_spatial_entities_delta_with_sidecar,
};
use oteryn_protocol_oteryn::{
    CommandStatus, Direction, MessageType, StateDeltaView, decode_command_result,
    decode_wire_envelope,
};

/// Assert the first logout, read the release once, and finish the TLS exchange.
pub(super) async fn asserted_logout<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
    client: &mut oteryn_dev_client::native_session::Session<S>,
    url: &str,
    trace: [u8; 16],
) -> TestResult<LogoutOutcome> {
    use sqlx::Connection;
    let mut database = sqlx::PgConnection::connect(url).await?;
    let session = client.join_snapshot().game_session_id;
    let outcome = client.logout().await?;
    let trace = super::uuid_text(&trace);
    let duplicates = client.take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(format!("duplicate outcomes through logout: {duplicates:?}").into());
    }
    if outcome.status != CommandStatus::Accepted || outcome.result != Some(LogoutResult::Accepted) {
        check_logout_diagnostics(&trace, outcome.command_id).await?;
        return Err(format!("asserted logout refused: trace={trace} {outcome:?}").into());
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
        return Err(
            format!("release absent at Accepted logout: session={session:?} {outcome:?}").into(),
        );
    }
    client.drain_through_logout(outcome).await?;
    super::evidence(&format!(
        "ASSERTED_LOGOUT session={session:?} command_id={} server_sequence={} tls=close_notify release=observed trace={trace}",
        outcome.command_id, outcome.result_server_sequence
    ));
    check_logout_diagnostics(&trace, outcome.command_id).await?;
    Ok(outcome)
}

async fn check_logout_diagnostics(trace: &str, command_id: u64) -> TestResult {
    let Some(path) =
        std::env::var_os("NODE_BOOT_ASSERTED_LOGOUT_LOG").filter(|path| !path.is_empty())
    else {
        return Ok(());
    };
    use tokio::io::AsyncBufReadExt;
    let mut lines = tokio::io::BufReader::new(tokio::fs::File::open(path).await?).lines();
    let mut retried = false;
    let mut recovered = false;
    let mut exhausted = false;
    while let Some(line) = lines.next_line().await? {
        match logout_diagnostic(&line, trace, command_id) {
            Some("holder_checkout_retry") => retried = true,
            Some("logout_fence_recovered") => recovered = true,
            Some("logout_fence_exhausted") => exhausted = true,
            _ => continue,
        }
        super::evidence(&format!("ASSERTED_LOGOUT_DIAGNOSTIC {line}"));
    }
    if exhausted || (retried && !recovered) {
        return Err(
            format!("BLOCKER-SERVER logout fence trace={trace} command_id={command_id}").into(),
        );
    }
    Ok(())
}

fn logout_diagnostic<'a>(line: &'a str, trace: &str, command_id: u64) -> Option<&'a str> {
    let fields = || line.split(|ch: char| ch.is_ascii_whitespace() || ch == '"');
    if !fields().any(|field| field.strip_prefix("trace=") == Some(trace))
        || !fields().any(|field| {
            field
                .strip_prefix("command_id=")
                .and_then(|id| id.parse().ok())
                == Some(command_id)
        })
    {
        return None;
    }
    fields()
        .filter_map(|field| field.strip_prefix("event="))
        .find(|event| {
            matches!(
                *event,
                "holder_checkout_retry" | "logout_fence_recovered" | "logout_fence_exhausted"
            )
        })
}

/// Execute the planned step exactly once and require its committed landing.
pub(super) async fn route_step<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
    client: &mut oteryn_dev_client::native_session::Session<S>,
    direction: super::StepDirection,
    expected: super::TilePos,
) -> TestResult<oteryn_dev_client::StepOutcome> {
    let before = client.world_spatial().actor_position;
    let outcome = client.step(direction).await?;
    let landing = super::tile(client.world_spatial().actor_position)?;
    if outcome.disposition == super::StepDisposition::Blocked {
        let occupants = client.world_entities().into_iter().flat_map(|entities| {
            entities.iter().filter_map(move |entity| {
                (entity.entity.identity != *entities.own_identity()
                    && matches!(
                        entity.kind,
                        EntityKind::Creature | EntityKind::Npc | EntityKind::Player
                    )
                    && super::tile(entity.position).ok() == Some(expected))
                .then_some(entity.entity)
            })
        });
        let occupant = super::harness_support::route_occupant(
            client.world_spatial().actor_position == before,
            occupants,
        );
        return Err(format!(
            "route step blocked at {expected:?} occupant={occupant:?} outcome={outcome:?}"
        )
        .into());
    }
    if outcome.status != CommandStatus::Accepted
        || outcome.disposition != super::StepDisposition::Moved
        || landing != expected
    {
        return Err(format!(
            "route step direction={direction:?} expected={expected:?} landing={landing:?} outcome={outcome:?}"
        ).into());
    }
    Ok(outcome)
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

    pub(super) fn require_admission(&self) -> TestResult {
        if !self.fields.inventory_capacity || self.last.is_none() {
            return Err("missing negotiated capacity frame after admission".into());
        }
        Ok(())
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

/// Decode the exact recorded client command envelopes; Session services the liveness frames.
pub(super) async fn captured_client_commands(mut wire: &[u8]) -> TestResult<Vec<Vec<u8>>> {
    let mut commands = Vec::new();
    while !wire.is_empty() {
        let frame = read_frame(&mut wire).await?;
        let envelope = decode_wire_envelope(&frame)?;
        envelope.validate(Direction::ClientToServer, true)?;
        match envelope.message_type() {
            MessageType::ClientCommand => commands.push(frame),
            MessageType::LivenessAck => {}
            other => return Err(format!("unexpected captured client frame {other:?}").into()),
        }
    }
    Ok(commands)
}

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
    if captured_client_commands(sent).await? != captured_client_commands(expected_commands).await? {
        return Err("production replay client commands differ from the capture".into());
    }
    Ok(rendered)
}
