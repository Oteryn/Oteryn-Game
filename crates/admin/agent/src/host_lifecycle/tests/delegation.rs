//! Host transitions that ADM-01 delegates to the supervisor.

use super::super::delegation::Authorization;
use super::transitions::{Bench, Host, NodeRoot, drained, last};
use super::*;

struct Delegated {
    bench: Bench,
    host: Host,
    root: NodeRoot,
}

impl Delegated {
    fn new(verb: &str) -> Result<Self, WireError> {
        let bench = Bench::new()?;
        let root = NodeRoot::new(&["launch-1", "launch-2"])?;
        let host = Host::running(root.store()?);
        host.delegation.replace(Some(Authorization {
            binding: serde_json::from_value(binding(&bench, verb))?,
            expires_at: unix_now()? + 600,
            assigned_world_id: bench.world.clone(),
        }));
        Ok(Self { bench, host, root })
    }

    fn draft(
        &self,
        state: &ExecutorState,
        verb: &str,
        arguments: serde_json::Value,
        dry_run: bool,
    ) -> Result<serde_json::Value, WireError> {
        let mut value = self.bench.draft(state, verb, arguments, dry_run)?;
        value["delegation"] = binding(&self.bench, verb);
        Ok(value)
    }

    async fn previewed(
        &self,
        state: &mut ExecutorState,
        verb: &str,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value, WireError> {
        let preview = self.draft(state, verb, arguments.clone(), true)?;
        let preview = self.bench.sign(preview)?;
        let receipt = result(self.bench.send(state, &self.host, &preview).await)?;
        let impact = receipt.impact.ok_or("delegated preview refused")?;
        assert_eq!(
            serde_json::to_value(&impact.delegation)?,
            binding(&self.bench, verb)
        );
        let mut value = self.draft(state, verb, arguments, false)?;
        value["controls"]["preview_digest"] = json!(impact.digest);
        Ok(value)
    }

    async fn refused(
        &self,
        state: &mut ExecutorState,
        value: serde_json::Value,
        error: HostError,
        case: &str,
    ) -> Result<(), WireError> {
        let admitted = state.journal.entries.len();
        let wire = self.bench.sign(value)?;
        let outcome = self.bench.send(state, &self.host, &wire).await;
        assert!(
            matches!(&outcome, Err(Refusal::Host(actual)) if *actual == error),
            "{case}: {outcome:?}"
        );
        assert_eq!(state.journal.entries.len(), admitted, "{case}");
        Ok(())
    }
}

fn binding(bench: &Bench, verb: &str) -> serde_json::Value {
    json!({
        "delegation_id": "delegation-1",
        "operation": "world-restart",
        "approved_verb": verb,
        "admin_operation_id": "operation-1",
        "request_digest": "7".repeat(64),
        "approval_id": "parent-approval",
        "world_id": bench.world,
        "node_id": bench.authority.node_id
    })
}

#[tokio::test]
async fn a_delegated_restart_runs_once_and_replays_after_consumption() -> Result<(), WireError> {
    let delegated = Delegated::new("restart")?;
    let (bench, host) = (&delegated.bench, &delegated.host);
    let mut state = bench.open()?;
    let value = delegated
        .previewed(&mut state, "restart", drained())
        .await?;
    let wire = bench.sign(value)?;
    let receipt = result(bench.send(&mut state, host, &wire).await)?;
    assert_eq!(
        (receipt.status, receipt.state),
        (HostReceiptStatus::Succeeded, HostState::Running)
    );
    assert_eq!(
        serde_json::to_value(&last(&state)?.command.delegation)?,
        binding(bench, "restart")
    );
    assert_eq!(
        delegated.root.selected("launch")?,
        Path::new("../launches/launch-2")
    );

    // The retry needs no live authorization. Another command cannot reuse it.
    drop(state);
    let mut state = bench.open()?;
    let live = host.delegation.replace(None);
    let replay = result(bench.send(&mut state, host, &wire).await)?;
    assert_eq!(
        serde_json::to_value(replay)?,
        serde_json::to_value(receipt)?
    );
    host.delegation.replace(live);
    for dry_run in [true, false] {
        let value = delegated.draft(&state, "restart", drained(), dry_run)?;
        delegated
            .refused(&mut state, value, HostError::DelegationConsumed, "reuse")
            .await?;
    }
    assert_eq!(host.effects(), ["stop", "advance", "start"]);
    Ok(())
}

#[tokio::test]
async fn a_delegated_start_needs_every_r4_control() -> Result<(), WireError> {
    let delegated = Delegated::new("start")?;
    let (bench, host) = (&delegated.bench, &delegated.host);
    host.unit.replace(UnitState::Stopped);
    host.launch.set("consumed");
    let mut state = bench.open()?;
    let value = delegated.previewed(&mut state, "start", json!({})).await?;
    for (field, missing, error) in [
        ("step_up_at", json!(null), HostError::ControlMissing),
        ("approvals", json!([]), HostError::ControlMissing),
        (
            "target_confirmation",
            json!(null),
            HostError::ControlMissing,
        ),
        ("preview_digest", json!(null), HostError::PreviewStale),
    ] {
        let mut value = value.clone();
        value["controls"][field] = missing;
        delegated.refused(&mut state, value, error, field).await?;
    }
    assert!(host.effects().is_empty());
    let receipt = result(bench.send(&mut state, host, &bench.sign(value)?).await)?;
    assert_eq!(receipt.state, HostState::Running);
    Ok(())
}

#[tokio::test]
async fn delegation_must_match_the_resolved_authorization() -> Result<(), WireError> {
    let delegated = Delegated::new("stop")?;
    let host = &delegated.host;
    let mut state = delegated.bench.open()?;
    let value = delegated.previewed(&mut state, "stop", drained()).await?;
    for (field, other, error) in [
        (
            "delegation_id",
            json!("delegation-2"),
            HostError::DelegationMissing,
        ),
        (
            "operation",
            json!("node-drain"),
            HostError::DelegationTargetMismatch,
        ),
        (
            "approved_verb",
            json!("restart"),
            HostError::DelegationVerbMismatch,
        ),
        (
            "admin_operation_id",
            json!("other"),
            HostError::DelegationTargetMismatch,
        ),
        (
            "request_digest",
            json!("8".repeat(64)),
            HostError::DelegationTargetMismatch,
        ),
        (
            "approval_id",
            json!("other"),
            HostError::DelegationTargetMismatch,
        ),
        (
            "world_id",
            json!("other"),
            HostError::DelegationTargetMismatch,
        ),
        (
            "node_id",
            json!("other"),
            HostError::DelegationTargetMismatch,
        ),
    ] {
        let mut value = value.clone();
        value["delegation"][field] = other;
        delegated.refused(&mut state, value, error, field).await?;
    }
    // A direct preview does not cover a delegated command, or the reverse.
    let mut direct = value.clone();
    direct["delegation"] = json!(null);
    delegated
        .refused(&mut state, direct, HostError::PreviewStale, "direct")
        .await?;
    let deploy = delegated.draft(&state, "status", json!({}), true)?;
    let mut deploy = deploy;
    deploy["delegation"]["approved_verb"] = json!("stop");
    delegated
        .refused(
            &mut state,
            deploy,
            HostError::DelegationVerbMismatch,
            "status",
        )
        .await?;

    let live = host.delegation.replace(None);
    delegated
        .refused(
            &mut state,
            value.clone(),
            HostError::DelegationMissing,
            "revoked",
        )
        .await?;
    let mut expired = live.clone().ok_or("no authorization")?;
    expired.expires_at = unix_now()?;
    host.delegation.replace(Some(expired));
    delegated
        .refused(
            &mut state,
            value.clone(),
            HostError::DelegationExpired,
            "expired",
        )
        .await?;
    let mut moved = live.clone().ok_or("no authorization")?;
    moved.assigned_world_id = HostId::try_from(String::from("other"))?;
    host.delegation.replace(Some(moved));
    delegated
        .refused(
            &mut state,
            value.clone(),
            HostError::DelegationTargetMismatch,
            "moved",
        )
        .await?;
    assert!(host.effects().is_empty());

    // No refusal or preview consumed the authorization.
    host.delegation.replace(live);
    let wire = delegated.bench.sign(value)?;
    let receipt = result(delegated.bench.send(&mut state, host, &wire).await)?;
    assert_eq!(receipt.state, HostState::Stopped);
    Ok(())
}

#[tokio::test]
async fn an_authorization_lost_after_admission_stops_before_the_effect() -> Result<(), WireError> {
    let delegated = Delegated::new("stop")?;
    let (bench, host) = (&delegated.bench, &delegated.host);
    let mut state = bench.open()?;
    let value = delegated.previewed(&mut state, "stop", drained()).await?;
    let wire = bench.sign(value)?;
    let run = state.execute_emitting(&wire, bench.authority.context(), host, |receipt| {
        if receipt.status == HostReceiptStatus::Accepted {
            host.delegation.replace(None);
        }
    });
    let receipt = result(run.await)?;
    assert_eq!(receipt.error, Some(HostError::DelegationMissing));
    assert_eq!(receipt.safe_point, HostSafePoint::BeforeEffect);
    assert!(host.effects().is_empty());
    Ok(())
}

#[tokio::test]
async fn a_preview_that_expires_during_the_host_read_admits_nothing() -> Result<(), WireError> {
    let delegated = Delegated::new("stop")?;
    let (bench, host) = (&delegated.bench, &delegated.host);
    let mut state = bench.open()?;
    let mut value = delegated.previewed(&mut state, "stop", drained()).await?;
    let expiry = last(&state)?
        .final_receipt
        .as_ref()
        .and_then(|receipt| receipt.impact.as_ref())
        .ok_or("no preview")?
        .expires_at
        .get();
    value["not_before"] = json!(expiry - 1);
    value["expires_at"] = json!(expiry + 59);
    let wire = bench.sign(value)?;
    let journal = fs::read(bench.directory.0.join("journal.json"))?;
    let entries = state.journal.entries.len();
    let reads = host.reads.get();
    let outcome = state
        .execute_emitting_at(
            &wire,
            bench.authority.context(),
            host,
            |_| {},
            || {
                Ok(if host.reads.get() == reads {
                    expiry - 1
                } else {
                    expiry
                })
            },
        )
        .await;
    assert!(
        matches!(outcome, Err(Refusal::Host(HostError::PreviewStale))),
        "{outcome:?}"
    );
    assert!(host.reads.get() > reads, "the host was read");
    assert_eq!(state.journal.entries.len(), entries);
    assert_eq!(fs::read(bench.directory.0.join("journal.json"))?, journal);
    assert!(host.effects().is_empty());

    // The same authorization still serves a command with a fresh preview.
    let value = delegated.previewed(&mut state, "stop", drained()).await?;
    let receipt = result(bench.send(&mut state, host, &bench.sign(value)?).await)?;
    assert_eq!(receipt.state, HostState::Stopped);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_crashed_delegated_command_stays_consumed() -> Result<(), WireError> {
    let delegated = Delegated::new("stop")?;
    let (bench, host) = (&delegated.bench, &delegated.host);
    let mut state = bench.open()?;
    let value = delegated.previewed(&mut state, "stop", drained()).await?;
    let wire = bench.sign(value)?;
    host.crash.set(Some("before-stop"));
    let mut state = bench.crash(state, host, &wire).await?;
    host.crash.set(None);
    let receipt = result(bench.send(&mut state, host, &wire).await)?;
    assert_eq!(receipt.state, HostState::Reconciling);
    let value = delegated.draft(&state, "stop", drained(), false)?;
    delegated
        .refused(
            &mut state,
            value,
            HostError::DelegationConsumed,
            "after crash",
        )
        .await?;
    assert!(host.effects().is_empty());
    Ok(())
}

#[tokio::test]
async fn a_delegated_ingress_cannot_drop_its_delegation() -> Result<(), WireError> {
    let delegated = Delegated::new("start")?;
    let bench = &delegated.bench;
    let mut state = bench.open()?;
    let live = delegated.host.delegation.borrow().clone();
    let live = live.ok_or("no authorization")?;
    let mut context = bench.authority.context();
    context.assigned_world_id = Some(&live.assigned_world_id);
    context.delegation = Some(oteryn_admin_contracts::HostDelegationAuthorization {
        binding: &live.binding,
        expires_at: live.expires_at,
        consumed: false,
    });
    let wire = bench.sign(bench.draft(&state, "start", json!({}), false)?)?;
    let outcome = state.execute(&wire, context, &delegated.host).await;
    assert!(matches!(
        outcome,
        Err(Refusal::Host(HostError::DelegationMissing))
    ));
    Ok(())
}
