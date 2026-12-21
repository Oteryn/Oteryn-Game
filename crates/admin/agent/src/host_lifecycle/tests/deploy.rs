//! Forward and rollback deployment of a signed, locally staged release.

use super::transitions::{Bench, Host, NodeRoot, RECEIPT, last};
use super::*;
use sha2::{Digest, Sha256};
use std::os::unix::fs::PermissionsExt;

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Stage one build and return its package digest.
fn stage(root: &NodeRoot, build: &[u8]) -> Result<String, WireError> {
    let manifest = format!("{}  bin/oteryn-game-server\n", hex(build));
    let package = hex(manifest.as_bytes());
    let release = root.path("releases").join(&package);
    fs::create_dir_all(release.join("bin"))?;
    fs::write(release.join("SHA256SUMS"), manifest)?;
    let binary = release.join("bin/oteryn-game-server");
    fs::write(&binary, build)?;
    fs::set_permissions(binary, fs::Permissions::from_mode(0o755))?;
    Ok(package)
}

fn arguments(bench: &Bench, package: &str, mode: &str) -> Result<serde_json::Value, WireError> {
    signed(
        bench,
        json!({
            "image_digest": "3".repeat(64), "git_sha": "2".repeat(40), "package_digest": package,
            "rules_abi": "rules-1", "migration_scope": "none", "rollback_safe": true,
            "signer_key_id": "test-release"
        }),
        mode,
    )
}

fn signed(
    bench: &Bench,
    mut release: serde_json::Value,
    mode: &str,
) -> Result<serde_json::Value, WireError> {
    release["signature"] = sign(&release, &bench.authority.signer)?.into();
    Ok(json!({ "release": release, "mode": mode, "drain_receipt": RECEIPT }))
}

/// A running node on build one, with build two staged.
struct Deployment {
    bench: Bench,
    root: NodeRoot,
    host: Host,
    old: String,
    new: String,
}

impl Deployment {
    fn new() -> Result<Self, WireError> {
        let root = NodeRoot::new(&["launch-1", "launch-2"])?;
        let old = stage(&root, b"build one")?;
        let new = stage(&root, b"build two")?;
        std::os::unix::fs::symlink(
            format!("../releases/{old}"),
            root.path("activation/current"),
        )?;
        let mut store = root.configured()?;
        store.rules_abi = Some(HostId::try_from(String::from("rules-1"))?);
        Ok(Self {
            bench: Bench::new()?,
            host: Host::running(Some(store)),
            root,
            old,
            new,
        })
    }

    fn wire(
        &self,
        state: &ExecutorState,
        arguments: serde_json::Value,
        dry_run: bool,
    ) -> Result<Vec<u8>, WireError> {
        self.bench
            .sign(self.bench.draft(state, "deploy", arguments, dry_run)?)
    }

    fn assert_active(&self, package: &str, case: &str) -> Result<(), WireError> {
        assert_eq!(
            self.root.selected("current")?,
            Path::new("../releases").join(package),
            "{case}"
        );
        Ok(())
    }
}

#[tokio::test]
async fn deploy_switches_a_verified_release_between_exit_and_new_readiness() -> Result<(), WireError>
{
    for mode in ["forward", "rollback"] {
        let deployment = Deployment::new()?;
        let (bench, host) = (&deployment.bench, &deployment.host);
        let mut state = bench.open()?;
        let arguments = arguments(bench, &deployment.new, mode)?;
        let preview = deployment.wire(&state, arguments.clone(), true)?;
        let receipt = result(bench.send(&mut state, host, &preview).await)?;
        assert!(receipt.impact.is_some(), "{mode}: {:?}", receipt.error);
        assert!(host.effects().is_empty());
        deployment.assert_active(&deployment.old, mode)?;

        let wire = deployment.wire(&state, arguments, false)?;
        let receipt = result(bench.send(&mut state, host, &wire).await)?;
        assert_eq!(
            (receipt.status, receipt.state, receipt.safe_point),
            (
                HostReceiptStatus::Succeeded,
                HostState::Running,
                HostSafePoint::AfterSwitch
            ),
            "{mode}: {:?}",
            receipt.error
        );
        assert_eq!(host.effects(), ["stop", "advance", "start"], "{mode}");
        deployment.assert_active(&deployment.new, mode)?;
        let effect = serde_json::to_value(&last(&state)?.effect)?;
        let release = &effect["Transitioned"]["release"];
        assert_eq!(release["previous"], json!(deployment.old), "{mode}");
        assert_eq!(release["current"], json!(deployment.new), "{mode}");

        drop(state);
        let mut reopened = bench.open()?;
        let replay = result(bench.send(&mut reopened, host, &wire).await)?;
        assert_eq!(
            serde_json::to_value(replay)?,
            serde_json::to_value(receipt)?
        );
        assert_eq!(host.effects(), ["stop", "advance", "start"], "{mode}");
    }
    Ok(())
}

#[tokio::test]
async fn deploy_refuses_release_trust_failures_before_a_host_read() -> Result<(), WireError> {
    let deployment = Deployment::new()?;
    let (bench, host) = (&deployment.bench, &deployment.host);
    let mut state = bench.open()?;
    let good = arguments(bench, &deployment.new, "rollback")?;
    let mut tampered = good.clone();
    tampered["release"]["git_sha"] = json!("4".repeat(40));
    let mut unpinned = good["release"].clone();
    unpinned["signer_key_id"] = json!("test-ops");
    let mut irreversible = good["release"].clone();
    irreversible["rollback_safe"] = json!(false);
    for release in [&mut unpinned, &mut irreversible] {
        release
            .as_object_mut()
            .ok_or("release shape")?
            .remove("signature");
    }
    for (case, arguments, error) in [
        ("tampered", tampered, HostError::ReleaseUntrusted),
        (
            "unpinned",
            signed(bench, unpinned, "forward")?,
            HostError::ReleaseUntrusted,
        ),
        (
            "irreversible",
            signed(bench, irreversible, "rollback")?,
            HostError::UnsafeRollback,
        ),
    ] {
        let wire = deployment.wire(&state, arguments, false)?;
        let outcome = bench.send(&mut state, host, &wire).await;
        assert!(
            matches!(&outcome, Err(Refusal::Host(actual)) if *actual == error),
            "{case}: {outcome:?}"
        );
    }
    assert_eq!(host.reads.get(), 0);
    assert!(state.journal.entries.is_empty());
    deployment.assert_active(&deployment.old, "trust")
}

#[tokio::test]
async fn deploy_refuses_failed_local_preconditions_while_the_node_runs() -> Result<(), WireError> {
    for case in [
        "expand-only",
        "maintenance",
        "abi",
        "no installed abi",
        "unstaged",
        "damaged",
        "active",
        "first rollback",
        "undrained",
        "no successor",
    ] {
        let mut deployment = Deployment::new()?;
        let mut release = json!({
            "image_digest": "3".repeat(64), "git_sha": "2".repeat(40),
            "package_digest": deployment.new, "rules_abi": "rules-1", "migration_scope": "none",
            "rollback_safe": true, "signer_key_id": "test-release"
        });
        let mut mode = "forward";
        match case {
            "expand-only" | "maintenance" => release["migration_scope"] = json!(case),
            "abi" => release["rules_abi"] = json!("rules-2"),
            "no installed abi" => {
                deployment.host.store.as_mut().ok_or("no store")?.rules_abi = None;
            }
            "unstaged" => release["package_digest"] = json!("5".repeat(64)),
            "damaged" => fs::write(
                deployment
                    .root
                    .path("releases")
                    .join(&deployment.new)
                    .join("bin/oteryn-game-server"),
                b"other",
            )?,
            "active" => release["package_digest"] = json!(deployment.old),
            "first rollback" => {
                mode = "rollback";
                fs::remove_file(deployment.root.path("activation/current"))?;
            }
            "undrained" => deployment.host.drained.set(false),
            _ => {
                deployment.host.next.replace(None);
            }
        }
        let arguments = signed(&deployment.bench, release, mode)?;
        let mut state = deployment.bench.open()?;
        for dry_run in [true, false] {
            let wire = deployment.wire(&state, arguments.clone(), dry_run)?;
            let receipt = result(
                deployment
                    .bench
                    .send(&mut state, &deployment.host, &wire)
                    .await,
            )?;
            assert_eq!(receipt.status, HostReceiptStatus::Failed, "{case}");
            assert_eq!(receipt.error, Some(HostError::PreconditionFailed), "{case}");
            assert_eq!(receipt.safe_point, HostSafePoint::BeforeEffect, "{case}");
        }
        assert!(deployment.host.effects().is_empty(), "{case}");
        if case != "first rollback" {
            deployment.assert_active(&deployment.old, case)?;
        }
    }
    Ok(())
}

#[tokio::test]
async fn a_refused_switch_leaves_the_old_release_stopped_and_startable() -> Result<(), WireError> {
    let deployment = Deployment::new()?;
    let (bench, host) = (&deployment.bench, &deployment.host);
    let mut state = bench.open()?;
    let arguments = arguments(bench, &deployment.new, "forward")?;
    let wire = deployment.wire(&state, arguments, false)?;
    let lock = fs::File::create(deployment.root.path("activation/.switch.lock"))?;
    lock.try_lock()?;
    let receipt = result(bench.send(&mut state, host, &wire).await)?;
    assert_eq!(receipt.status, HostReceiptStatus::Failed);
    assert_eq!(
        (receipt.state, receipt.safe_point),
        (HostState::Stopped, HostSafePoint::AfterSave)
    );
    assert_eq!(host.effects(), ["stop"]);
    deployment.assert_active(&deployment.old, "refused switch")?;

    drop(lock);
    let start = bench.sign(bench.draft(&state, "start", json!({}), false)?)?;
    let receipt = result(bench.send(&mut state, host, &start).await)?;
    assert_eq!(receipt.state, HostState::Running);
    deployment.assert_active(&deployment.old, "restarted")
}

#[tokio::test(start_paused = true)]
async fn a_failure_after_the_switch_never_rolls_back_by_itself() -> Result<(), WireError> {
    let deployment = Deployment::new()?;
    let (bench, host) = (&deployment.bench, &deployment.host);
    let mut state = bench.open()?;
    let arguments = arguments(bench, &deployment.new, "forward")?;
    let wire = deployment.wire(&state, arguments, false)?;
    host.fail.set(Some("readiness"));
    let receipt = result(bench.send(&mut state, host, &wire).await)?;
    assert_eq!(receipt.status, HostReceiptStatus::Failed);
    assert_eq!(
        (receipt.state, receipt.safe_point),
        (HostState::Reconciling, HostSafePoint::AfterSwitch)
    );
    assert_eq!(host.effects(), ["stop", "advance", "start"]);
    deployment.assert_active(&deployment.new, "unready")
}

#[tokio::test(start_paused = true)]
async fn a_crash_during_deploy_never_repeats_an_effect() -> Result<(), WireError> {
    for (crash, safe_point, effects, switched) in [
        ("before-stop", HostSafePoint::AfterSave, &[][..], false),
        ("after-stop", HostSafePoint::AfterSave, &["stop"], false),
        (
            "after-advance",
            HostSafePoint::AfterSave,
            &["stop", "advance"],
            true,
        ),
        (
            "before-start",
            HostSafePoint::AfterSwitch,
            &["stop", "advance"],
            true,
        ),
        (
            "after-start",
            HostSafePoint::AfterSwitch,
            &["stop", "advance", "start"],
            true,
        ),
    ] {
        let deployment = Deployment::new()?;
        let (bench, host) = (&deployment.bench, &deployment.host);
        let state = bench.open()?;
        let arguments = arguments(bench, &deployment.new, "forward")?;
        let wire = deployment.wire(&state, arguments, false)?;
        host.crash.set(Some(crash));
        let mut state = bench.crash(state, host, &wire).await?;
        host.crash.set(None);
        let receipt = result(bench.send(&mut state, host, &wire).await)?;
        assert_eq!(
            (receipt.state, receipt.safe_point),
            (HostState::Reconciling, safe_point),
            "{crash}"
        );
        assert_eq!(host.effects(), effects, "{crash}");
        let active = if switched {
            &deployment.new
        } else {
            &deployment.old
        };
        deployment.assert_active(active, crash)?;
    }
    Ok(())
}
