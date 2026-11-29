//! Shared strict assertions for stateful Node Boot journeys.
use super::{CommandStatus, StepDirection, StepDisposition, TestResult, TilePos, evidence, tile};
use oteryn_dev_client::DevClientSession;
use sqlx::Connection;

pub(super) async fn asserted_logout(client: &mut DevClientSession, url: &str) -> TestResult {
    let session = client.join_snapshot().game_session_id;
    let mut database = sqlx::PgConnection::connect(url).await?;
    let outcome = client.session_mut().logout().await?;
    if outcome.status != CommandStatus::Accepted
        || outcome.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
        || !client.session_mut().take_duplicate_outcomes().is_empty()
    {
        return Err(format!("step=logout observed={outcome:?}").into());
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
        return Err(format!("step=logout release absent at Accepted: {outcome:?}").into());
    }
    client.session_mut().drain_through_logout(outcome).await?;
    evidence(&format!(
        "ASSERTED_LOGOUT session={session:?} command_id={} server_sequence={} tls=close_notify release=observed",
        outcome.command_id, outcome.result_server_sequence
    ));
    Ok(())
}

/// Assert a single planned step without resending or routing around a refusal.
pub(super) async fn route_step(
    client: &mut DevClientSession,
    direction: StepDirection,
    expected: TilePos,
) -> TestResult {
    let reply = client.step(direction).await?;
    let actual = tile(client.world_spatial().actor_position)?;
    if reply.disposition == StepDisposition::Moved
        && actual == expected
        && reply.world_spatial_delta.is_some()
    {
        return Ok(());
    }
    let occupant = client.world_entities().and_then(|entities| {
        entities
            .iter()
            .find(|entity| tile(entity.position).is_ok_and(|at| at == expected))
    });
    Err(format!(
        "step=house-route command_id={} sequence={} status={:?} disposition={:?} expected={expected:?} actual={actual:?} occupant={:?}",
        reply.command_id,
        reply.result_server_sequence,
        reply.status,
        reply.disposition,
        occupant.map(|entity| entity.entity),
    ).into())
}

/// Rotation and logout have no carrying-capacity or inventory side effects.
pub(super) struct CapacityAssertions(
    Option<oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity>,
);

impl CapacityAssertions {
    pub(super) fn from_setup(events: Vec<oteryn_dev_client::SessionEvent>) -> Self {
        Self(
            events
                .into_iter()
                .filter_map(|event| match event {
                    oteryn_dev_client::SessionEvent::InventoryCapacity(delta) => Some(delta.value),
                    _ => None,
                })
                .last(),
        )
    }

    pub(super) fn check_collateral(
        &self,
        events: Vec<oteryn_dev_client::SessionEvent>,
    ) -> TestResult {
        use oteryn_dev_client::SessionEvent;
        for event in events {
            match event {
                SessionEvent::InventoryCapacity(delta) if self.0 == Some(delta.value) => {}
                SessionEvent::InventoryCapacity(delta) => {
                    return Err(format!(
                        "unexpected capacity publication at {}: {:?} -> {:?}",
                        delta.server_sequence, self.0, delta.value
                    )
                    .into());
                }
                _ => {
                    return Err(
                        format!("unexpected rotation or logout publication: {event:?}").into(),
                    );
                }
            }
        }
        Ok(())
    }
}
