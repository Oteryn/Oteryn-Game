//! First provisioning of a node root from an installed local profile.

use super::install::{SPEC, hex};
use super::transitions::{Bench, Host, NodeRoot};
use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};

/// An installed profile and an empty node root.
struct Profile {
    root: NodeRoot,
    profiles: TestDirectory,
    arguments: serde_json::Value,
}

impl Profile {
    fn new() -> Result<Self, WireError> {
        let root = NodeRoot(TestDirectory::new()?);
        let profiles = TestDirectory::new()?;
        files::create_dir(profiles.0.join("local-world"))?;
        files::write(profiles.0.join("local-world/node.toml"), SPEC)?;
        Ok(Self {
            root,
            profiles,
            arguments: json!({"profile_id": "local-world", "nodespec_digest": hex(SPEC.as_bytes())}),
        })
    }

    fn store(&self) -> Result<Option<NodeStore>, WireError> {
        let mut store = self.root.configured()?;
        store.profile_root = Some(self.profiles.0.clone());
        Ok(Some(store))
    }
}

#[tokio::test]
async fn provision_node_opens_a_directory_an_interrupted_run_left_closed() -> Result<(), WireError>
{
    let profile = Profile::new()?;
    let nodespecs = profile.root.path("nodespecs");
    files::create_dir(&nodespecs)?;
    fs::set_permissions(&nodespecs, fs::Permissions::from_mode(0o700))?;
    let bench = Bench::new()?;
    let mut state = bench.open()?;
    let host = Host::stopped(profile.store()?);
    let wire = bench
        .previewed(
            &mut state,
            &host,
            "provision-node",
            profile.arguments.clone(),
        )
        .await?;
    let receipt = result(bench.send(&mut state, &host, &wire).await)?;
    assert_eq!(receipt.status, HostReceiptStatus::Succeeded);
    assert_eq!(
        fs::metadata(&nodespecs)?.permissions().mode() & 0o777,
        0o755
    );
    Ok(())
}

#[tokio::test]
async fn provision_node_creates_the_layout_from_an_installed_profile_once() -> Result<(), WireError>
{
    let profile = Profile::new()?;
    let bench = Bench::new()?;
    let mut state = bench.open()?;
    let host = Host::stopped(profile.store()?);
    let wire = bench
        .previewed(
            &mut state,
            &host,
            "provision-node",
            profile.arguments.clone(),
        )
        .await?;
    assert!(!profile.root.path("activation").exists(), "preview effect");
    let receipt = result(bench.send(&mut state, &host, &wire).await)?;
    assert_eq!(
        (receipt.status, receipt.state, receipt.safe_point),
        (
            HostReceiptStatus::Succeeded,
            HostState::Stopped,
            HostSafePoint::Reconciled
        )
    );
    for name in [
        "activation",
        "releases",
        "launches",
        "nodespecs",
        "certificates",
    ] {
        assert!(profile.root.path(name).is_dir(), "{name}");
    }
    let active = profile.root.path("activation").join("nodespec/node.toml");
    assert_eq!(fs::read_to_string(active)?, SPEC);
    assert!(
        host.effects().is_empty(),
        "provisioning never starts a unit"
    );

    drop(state);
    let mut reopened = bench.open()?;
    let replay = result(bench.send(&mut reopened, &host, &wire).await)?;
    assert_eq!(
        serde_json::to_value(replay)?,
        serde_json::to_value(receipt)?
    );
    // A provisioned root is never provisioned again.
    let again =
        bench.sign(bench.draft(&reopened, "provision-node", profile.arguments.clone(), true)?)?;
    let receipt = result(bench.send(&mut reopened, &host, &again).await)?;
    assert_eq!(receipt.error, Some(HostError::PreconditionFailed));
    Ok(())
}

#[tokio::test]
async fn provision_node_refuses_unknown_profiles_and_live_nodes() -> Result<(), WireError> {
    for case in [
        "unknown profile",
        "other digest",
        "no profiles",
        "linked profile",
        "running",
        "missing root",
        "no store",
    ] {
        let mut profile = Profile::new()?;
        let mut host = Host::stopped(profile.store()?);
        match case {
            "unknown profile" => profile.arguments["profile_id"] = json!("cloud"),
            "other digest" => profile.arguments["nodespec_digest"] = json!("5".repeat(64)),
            "no profiles" => host.store = profile.root.store()?,
            "linked profile" => {
                let path = profile.profiles.0.join("local-world");
                fs::rename(&path, profile.profiles.0.join("moved"))?;
                symlink("moved", &path)?;
            }
            "running" => host = Host::running(profile.store()?),
            "missing root" => fs::remove_dir(&profile.root.0.0)?,
            _ => host.store = None,
        }
        let bench = Bench::new()?;
        let mut state = bench.open()?;
        let wire = bench.sign(bench.draft(
            &state,
            "provision-node",
            profile.arguments.clone(),
            true,
        )?)?;
        let receipt = result(bench.send(&mut state, &host, &wire).await)?;
        assert_eq!(receipt.error, Some(HostError::PreconditionFailed), "{case}");
        assert!(receipt.impact.is_none(), "{case}");
        assert!(!profile.root.path("activation").exists(), "{case}");
    }
    Ok(())
}

#[tokio::test]
async fn an_interrupted_provisioning_requires_reconciliation() -> Result<(), WireError> {
    let profile = Profile::new()?;
    let bench = Bench::new()?;
    let mut state = bench.open()?;
    let host = Host::stopped(profile.store()?);
    let wire = bench
        .previewed(
            &mut state,
            &host,
            "provision-node",
            profile.arguments.clone(),
        )
        .await?;
    let mut state = bench.interrupt(state, &host, &wire).await?;
    let receipt = result(bench.send(&mut state, &host, &wire).await)?;
    assert_eq!(receipt.state, HostState::Reconciling);
    assert_eq!(state.open_reconciliations().len(), 1);
    Ok(())
}

/// An interrupted attempt can leave a staged configuration behind.
#[tokio::test]
async fn provisioning_never_selects_a_configuration_the_service_cannot_read()
-> Result<(), WireError> {
    for closed in ["", "node.toml"] {
        let profile = Profile::new()?;
        let staged = profile.root.path("nodespecs").join(hex(SPEC.as_bytes()));
        files::create_dir_all(&staged)?;
        files::write(staged.join("node.toml"), SPEC)?;
        let mode = if closed.is_empty() { 0o700 } else { 0o600 };
        fs::set_permissions(staged.join(closed), fs::Permissions::from_mode(mode))?;
        let bench = Bench::new()?;
        let mut state = bench.open()?;
        let host = Host::stopped(profile.store()?);
        let wire = bench
            .previewed(
                &mut state,
                &host,
                "provision-node",
                profile.arguments.clone(),
            )
            .await?;
        let receipt = result(bench.send(&mut state, &host, &wire).await)?;
        assert_eq!(receipt.state, HostState::Reconciling, "{closed}");
        assert!(profile.root.selected("nodespec").is_err(), "{closed}");
    }
    Ok(())
}
