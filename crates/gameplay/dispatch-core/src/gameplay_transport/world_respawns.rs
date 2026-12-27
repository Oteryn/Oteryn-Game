//! Core part of `gameplay_transport::world_respawns`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod raven_herb;
pub mod secret_chamber_blooms;
pub mod timira_water;

use super::operator_event;
use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::owner_timer::OwnerClock;
use crate::gameplay_transport::AdmissionOwners;
use crate::monster_owner_cycle::respawn_job::RespawnExit;
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_entities::ScopeRuntimeAssignmentBinding;
use sqlx::types::Uuid;

impl AdmissionOwners<'_, '_, '_> {
    pub async fn refresh_competitive_respawn(&self, shutdown: &CancellationToken) {
        let mut timer = tokio::time::interval(std::time::Duration::from_secs(15));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        while stopping_first(timer.tick(), shutdown).await.is_some() {
            let load = self
                .root
                .with_background_operation(self.root.competitive_quest_respawn(self.world_id));
            let Some(result) = stopping_first(load, shutdown).await else {
                return;
            };
            if let Ok(modifier) = result {
                let modifier = modifier.and_then(|(rate, expiry)| {
                    let now = crate::world_clock::now_utc_ms()?;
                    let expires = u64::try_from(expiry).ok()?.checked_mul(1000)?;
                    let remaining = expires.checked_sub(now)?;
                    let deadline = std::time::Instant::now()
                        .checked_add(std::time::Duration::from_millis(remaining))?;
                    Some((rate, deadline))
                });
                let Some(mut runtime) = stopping_first(self.runtime.lock(), shutdown).await else {
                    return;
                };
                let _ = runtime.install_competitive_respawn(modifier);
            }
        }
    }
}

pub fn log_scope(scope: RuntimeScopeRefV1) -> String {
    let world = Uuid::from_bytes(*scope.world_id().as_bytes());
    match scope {
        RuntimeScopeRefV1::Channel { channel_id, .. } => {
            format!(
                "channel:{world}/{}",
                Uuid::from_bytes(*channel_id.as_bytes())
            )
        }
        RuntimeScopeRefV1::Instance { instance_id, .. } => {
            format!("instance:{world}/{}", Uuid::from_bytes(instance_id))
        }
    }
}

pub fn binding_fields(
    expected: Option<ScopeRuntimeAssignmentBinding>,
    actual: Option<ScopeRuntimeAssignmentBinding>,
) -> String {
    let fields = |binding: Option<ScopeRuntimeAssignmentBinding>| {
        binding.map_or_else(
            || ("unknown".to_owned(), "unknown".to_owned()),
            |binding| {
                (
                    binding.scope_generation().get().to_string(),
                    Uuid::from_bytes(*binding.node_id().as_bytes()).to_string(),
                )
            },
        )
    };
    let (expected_generation, expected_node) = fields(expected);
    let (actual_generation, actual_node) = fields(actual);
    format!(
        "expected_generation={expected_generation} actual_generation={actual_generation} expected_node={expected_node} actual_node={actual_node}"
    )
}

pub fn log_respawn_owner_exit(
    owner: &str,
    reason: RespawnExit,
    scope: RuntimeScopeRefV1,
    expected: Option<ScopeRuntimeAssignmentBinding>,
    actual: Option<ScopeRuntimeAssignmentBinding>,
    cause: Option<&str>,
) {
    let scope = log_scope(scope);
    let bindings = binding_fields(expected, actual);
    let cause = cause.map_or_else(String::new, |cause| format!(" cause={cause}"));
    operator_event(&format!(
        "event=gameplay_respawn_owner_exit owner={owner} reason={reason:?} scope={scope} {bindings}{cause}"
    ));
}

pub async fn stopping_first<T>(
    work: impl Future<Output = T>,
    shutdown: &CancellationToken,
) -> Option<T> {
    let mut stop = std::pin::pin!(shutdown.cancelled());
    let mut work = std::pin::pin!(work);
    std::future::poll_fn(|cx| {
        if stop.as_mut().poll(cx).is_ready() {
            return std::task::Poll::Ready(None);
        }
        work.as_mut().poll(cx).map(Some)
    })
    .await
}
