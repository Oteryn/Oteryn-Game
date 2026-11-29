//! Shared assertions for indexed qualification rows.

use super::TestResult;
use oteryn_dev_client::{DevClientSession, native_session::LogoutOutcome};
use oteryn_protocol_oteryn::{
    CommandStatus, StateDeltaView,
    inventory_capacity::InventoryCapacity,
    logout::LogoutResult,
    world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
    world_spatial_entities::{
        DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, DeltaSidecar, EntityFields, EntityRef,
        decode_world_spatial_entities_delta_with_sidecar,
    },
};
use std::time::Duration;

type MechanicLogoutReport = (Option<LogoutResult>, String, usize, bool);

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

/// Send one asserted route step and require the planned destination.
pub(super) async fn route_step(
    client: &mut DevClientSession,
    direction: super::StepDirection,
    expected: super::TilePos,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::StepDisposition;

    let before = super::tile(client.world_spatial().actor_position)?;
    let reply = client.step(direction).await?;
    let after = super::tile(client.world_spatial().actor_position)?;
    if reply.disposition == StepDisposition::Blocked {
        let occupant = route_occupant(
            before == after,
            client
                .world_entities()
                .into_iter()
                .flat_map(|view| view.iter())
                .filter_map(|entity| {
                    (super::tile(entity.position).ok() == Some(expected)).then_some(entity.entity)
                }),
        );
        return Err(format!("route blocked at {expected:?}: {occupant:?}; reply={reply:?}").into());
    }
    if reply.status != CommandStatus::Accepted
        || reply.disposition != StepDisposition::Moved
        || reply.world_spatial_delta.is_none()
        || after != expected
        || after == before
    {
        return Err(format!(
            "route {direction:?}: expected={expected:?} observed={after:?} reply={reply:?}"
        )
        .into());
    }
    super::verdict::Harness::global().progress("verified-route-landing");
    super::evidence(&format!(
        "ROUTE_STEP command_id={} server_sequence={} landing={after:?} wait_ms={}",
        reply.command_id, reply.result_server_sequence, reply.step_wait_ms
    ));
    if reply.step_wait_ms != 0 {
        client
            .service_liveness(Duration::from_millis(u64::from(reply.step_wait_ms)))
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

/// A committed weight change with a wire sequence barrier.
#[allow(dead_code)] // Row migrations are separate from the shared harness lane.
pub(in crate::qualification) struct CapacityChange {
    after_sequence: u64,
    weight_delta: i64,
    command_id: Option<u64>,
}

#[allow(dead_code)] // Row migrations are separate from the shared harness lane.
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

    pub(super) fn observe_capacity(
        &mut self,
        current: InventoryCapacity,
        sequence: u64,
        expected_change: &mut Option<CapacityChange>,
    ) -> TestResult {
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

    pub(super) fn require_initial(&self) -> TestResult {
        if self.last.is_none() {
            return Err("missing initial inventory capacity publication".into());
        }
        Ok(())
    }
}
