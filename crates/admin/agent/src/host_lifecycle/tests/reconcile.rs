//! Clearing the gate that an unproven effect leaves behind.

use super::transitions::{Bench, Host, NodeRoot, drained, last};
use super::*;

/// A host whose restart ended without proof, and the audit ID of that failure.
struct Incident {
    bench: Bench,
    host: Host,
    _root: NodeRoot,
    id: HostId,
}

impl Incident {
    async fn new() -> Result<(Self, ExecutorState), WireError> {
        let bench = Bench::new()?;
        let root = NodeRoot::new(&["launch-1", "launch-2", "launch-3"])?;
        let host = Host::running(root.store()?);
        let mut state = bench.open()?;
        let wire = bench
            .previewed(&mut state, &host, "stop", drained())
            .await?;
        host.crash.set(Some("after-stop"));
        let state = bench.crash(state, &host, &wire).await?;
        host.crash.set(None);
        let id = last(&state)?.accepted.audit_id.clone();
        Ok((
            Self {
                bench,
                host,
                _root: root,
                id,
            },
            state,
        ))
    }

    /// The digest of a signed status preview, taken after the failure.
    async fn evidence(&self, state: &mut ExecutorState) -> Result<HostHash, WireError> {
        let preview = self
            .bench
            .preview(state, &self.host, "status", &json!({}))
            .await?;
        Ok(preview.expected_revision)
    }

    fn arguments(&self, evidence: &HostHash) -> serde_json::Value {
        json!({ "reconciliation_id": self.id, "evidence_digest": evidence })
    }

    async fn refused(
        &self,
        state: &mut ExecutorState,
        arguments: serde_json::Value,
        case: &str,
    ) -> Result<(), WireError> {
        let value = self
            .bench
            .draft(state, "clear-reconciliation", arguments, true)?;
        let wire = self.bench.sign(value)?;
        let receipt = result(self.bench.send(state, &self.host, &wire).await)?;
        assert_eq!(receipt.error, Some(HostError::PreconditionFailed), "{case}");
        assert!(receipt.impact.is_none(), "{case}");
        assert_eq!(state.open_reconciliations().len(), 1, "{case}");
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn clear_reconciliation_reopens_the_host_and_keeps_the_failed_effect() -> Result<(), WireError>
{
    let (incident, mut state) = Incident::new().await?;
    let (bench, host) = (&incident.bench, &incident.host);
    let failed = serde_json::to_value(last(&state)?)?;
    let position = state.journal.entries.len() - 1;
    let evidence = incident.evidence(&mut state).await?;
    let wire = bench
        .previewed(
            &mut state,
            host,
            "clear-reconciliation",
            incident.arguments(&evidence),
        )
        .await?;
    assert_eq!(state.open_reconciliations().len(), 1, "preview effect");
    let sequence = state.journal.entries.len() as u64;
    let receipt = result(bench.send(&mut state, host, &wire).await)?;
    assert_eq!(
        (receipt.status, receipt.state, receipt.safe_point),
        (
            HostReceiptStatus::Succeeded,
            HostState::Stopped,
            HostSafePoint::Reconciled
        )
    );
    assert_eq!(
        receipt.seq.get(),
        sequence + 1,
        "the high-water mark moves on"
    );
    assert!(state.open_reconciliations().is_empty());
    assert_eq!(
        serde_json::to_value(&state.journal.entries[position])?,
        failed
    );

    drop(state);
    let mut state = bench.open()?;
    assert!(state.open_reconciliations().is_empty());
    let replay = result(bench.send(&mut state, host, &wire).await)?;
    assert_eq!(
        serde_json::to_value(replay)?,
        serde_json::to_value(receipt)?
    );
    // A cleared incident is closed for good, and the host accepts changes again.
    let repeated = bench.sign(bench.draft(
        &state,
        "clear-reconciliation",
        incident.arguments(&evidence),
        true,
    )?)?;
    let receipt = result(bench.send(&mut state, host, &repeated).await)?;
    assert_eq!(receipt.error, Some(HostError::PreconditionFailed));
    let start = bench.sign(bench.draft(&state, "start", json!({}), false)?)?;
    let receipt = result(bench.send(&mut state, host, &start).await)?;
    assert_eq!(receipt.state, HostState::Running);
    assert_eq!(host.effects(), ["stop", "advance", "start"]);
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn clear_reconciliation_requires_current_evidence_of_a_settled_host() -> Result<(), WireError>
{
    let (incident, mut state) = Incident::new().await?;
    let invented = HostHash::try_from("6".repeat(64))?;
    incident
        .refused(&mut state, incident.arguments(&invented), "invented")
        .await?;
    let evidence = incident.evidence(&mut state).await?;
    incident
        .refused(
            &mut state,
            json!({ "reconciliation_id": "other", "evidence_digest": evidence }),
            "other incident",
        )
        .await?;

    let host = &incident.host;
    host.unit.replace(UnitState::Failed);
    incident
        .refused(&mut state, incident.arguments(&evidence), "changed host")
        .await?;
    // Fresh evidence of an unsettled host proves nothing.
    for (unit, launch) in [
        (UnitState::Unknown, "consumed"),
        (UnitState::Running("invocation-3".into()), "registered"),
        (UnitState::Stopped, "held"),
    ] {
        let case = format!("{unit:?} {launch}");
        host.unit.replace(unit);
        host.launch.set(launch);
        let evidence = incident.evidence(&mut state).await?;
        incident
            .refused(&mut state, incident.arguments(&evidence), &case)
            .await?;
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn clear_reconciliation_needs_two_admins_and_a_preview() -> Result<(), WireError> {
    let (incident, mut state) = Incident::new().await?;
    let evidence = incident.evidence(&mut state).await?;
    let arguments = incident.arguments(&evidence);
    let bench = &incident.bench;
    let draft = bench.draft(&state, "clear-reconciliation", arguments, false)?;
    let mut alone = draft.clone();
    alone["controls"]["approvals"] = json!([]);
    for (value, error) in [
        (draft, HostError::PreviewStale),
        (alone, HostError::ControlMissing),
    ] {
        let outcome = bench
            .send(&mut state, &incident.host, &bench.sign(value)?)
            .await;
        assert!(
            matches!(&outcome, Err(Refusal::Host(actual)) if *actual == error),
            "{outcome:?}"
        );
    }
    assert_eq!(state.open_reconciliations().len(), 1);
    Ok(())
}

/// The clear effect is one journal write, so an interruption leaves the gate
/// closed and the next attempt starts over.
#[tokio::test(start_paused = true)]
async fn an_interrupted_clear_keeps_the_gate_closed() -> Result<(), WireError> {
    let (incident, mut state) = Incident::new().await?;
    let (bench, host) = (&incident.bench, &incident.host);
    let evidence = incident.evidence(&mut state).await?;
    let arguments = incident.arguments(&evidence);
    let wire = bench
        .previewed(&mut state, host, "clear-reconciliation", arguments.clone())
        .await?;
    let path = bench.directory.0.join("journal.json");
    let mut admitted = None;
    let run = state.execute_emitting(&wire, bench.authority.context(), host, |receipt| {
        if receipt.status == HostReceiptStatus::Accepted {
            admitted = Some(fs::read(&path));
        }
    });
    result(run.await)?;
    drop(state);
    files::write(&path, admitted.ok_or("not admitted")??)?;

    let mut state = bench.open()?;
    assert_eq!(state.open_reconciliations().len(), 1);
    let receipt = result(bench.send(&mut state, host, &wire).await)?;
    assert_eq!(receipt.status, HostReceiptStatus::Failed);
    let retry = bench
        .previewed(&mut state, host, "clear-reconciliation", arguments)
        .await?;
    let receipt = result(bench.send(&mut state, host, &retry).await)?;
    assert_eq!(receipt.status, HostReceiptStatus::Succeeded);
    Ok(())
}
