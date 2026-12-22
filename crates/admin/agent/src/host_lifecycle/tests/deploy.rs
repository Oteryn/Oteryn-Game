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

/// The pins of one content build, as a release and a configuration carry them.
fn pins(content: &str, start_x: u16) -> String {
    let digest = hex(content.as_bytes());
    format!(
        "[readiness]\ncontent_revision = \"{content}\"\nmap_revision = \"{digest}\"\n\n\
         [world_bundle]\ncontent_revision = \"world-{content}\"\ndigest = \"{digest}\"\n\
         project_format_version = \"project-1\"\nstart_floor = 7\nstart_x = {start_x}\n\
         start_y = 20\nworld_schema_version = \"schema-1\"\n"
    )
}

/// The same pins with values that no release may set.
fn spec(pins: &str) -> String {
    format!("[listener]\nmax_connections = 64\n\n{pins}production = false\n")
}

/// Stage one build with its content pins and return its package digest.
fn stage(root: &NodeRoot, build: &[u8], pins: &str) -> Result<String, WireError> {
    let manifest = format!(
        "{}  bin/oteryn-game-server\n{}  nodespec/content.toml\n",
        hex(build),
        hex(pins.as_bytes())
    );
    let package = hex(manifest.as_bytes());
    let release = root.path("releases").join(&package);
    files::create_dir_all(release.join("bin"))?;
    files::create_dir(release.join("nodespec"))?;
    files::write(release.join("nodespec/content.toml"), pins)?;
    files::write(release.join("SHA256SUMS"), manifest)?;
    let binary = release.join("bin/oteryn-game-server");
    files::write(&binary, build)?;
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
    /// The selected configuration before the deploy.
    spec: String,
}

impl Deployment {
    fn new() -> Result<Self, WireError> {
        Self::with_pins(&pins("two", 20))
    }

    /// Build two carries `next`. The node runs the pins of content one.
    fn with_pins(next: &str) -> Result<Self, WireError> {
        let root = NodeRoot::new(&["launch-1", "launch-2", "launch-3"])?;
        let old = stage(&root, b"build one", &pins("one", 10))?;
        let new = stage(&root, b"build two", next)?;
        let text = spec(&pins("one", 10));
        let spec = hex(text.as_bytes());
        files::create_dir_all(root.path("nodespecs").join(&spec))?;
        files::write(root.path("nodespecs").join(&spec).join("node.toml"), text)?;
        std::os::unix::fs::symlink(
            format!("../nodespecs/{spec}"),
            root.path("activation/nodespec"),
        )?;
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
            spec,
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

    /// The pair that the last command intended, recorded even without an outcome.
    fn assert_planned(&self, state: &ExecutorState, case: &str) -> Result<(), WireError> {
        let entry = serde_json::to_value(last(state)?)?;
        assert_eq!(entry["effect"], json!("IssuedUnknown"), "{case}");
        let planned = &entry["planned"];
        assert_eq!(planned["previous"], json!(self.old), "{case}");
        assert_eq!(planned["current"], json!(self.new), "{case}");
        assert_eq!(planned["nodespec"]["previous"], json!(self.spec), "{case}");
        let next = planned["nodespec"]["current"].as_str().ok_or("no pair")?;
        assert_eq!(next, self.next_spec()?, "{case}");
        Ok(())
    }

    /// The digest of the configuration with the pins of build two.
    fn next_spec(&self) -> Result<String, WireError> {
        Ok(hex(self.next_text()?.as_bytes()))
    }

    fn next_text(&self) -> Result<String, WireError> {
        let next = spec(&pins("two", 20)).parse::<toml::Table>()?;
        Ok(toml::to_string(&next)?)
    }

    /// The selected configuration as text.
    fn active_spec(&self) -> Result<String, WireError> {
        Ok(fs::read_to_string(
            self.root.path("activation/nodespec/node.toml"),
        )?)
    }

    /// The release and the configuration for its content are selected together.
    fn assert_active(&self, package: &str, case: &str) -> Result<(), WireError> {
        let old = package == self.old;
        assert_eq!(
            self.root.selected("nodespec")? == Path::new("../nodespecs").join(&self.spec),
            old,
            "{case}"
        );
        let (content, start_x) = if old { ("one", 10) } else { ("two", 20) };
        assert_eq!(
            self.active_spec()?.parse::<toml::Table>()?,
            spec(&pins(content, start_x)).parse::<toml::Table>()?,
            "{case}"
        );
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
        assert_eq!(
            release["nodespec"],
            json!({ "previous": deployment.spec, "current": hex(deployment.active_spec()?.as_bytes()) }),
            "{mode}"
        );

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
        "no configuration",
        "undrained",
        "stale launch secret",
        "damaged configuration",
        "linked configuration",
        "closed configuration",
        "closed configuration directory",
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
            "damaged" => files::write(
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
            "no configuration" => {
                fs::remove_file(deployment.root.path("activation/nodespec"))?;
            }
            "undrained" => deployment.host.drained.set(false),
            "stale launch secret" => deployment.host.secret.set([1; 32]),
            // The configuration the deploy would select is already staged.
            "damaged configuration" => {
                let staged = deployment
                    .root
                    .path("nodespecs")
                    .join(deployment.next_spec()?);
                files::create_dir(&staged)?;
                files::write(staged.join("node.toml"), "[listener]\n")?;
            }
            // Root can read it, the service account cannot.
            "closed configuration" | "closed configuration directory" => {
                let staged = deployment
                    .root
                    .path("nodespecs")
                    .join(deployment.next_spec()?);
                files::create_dir(&staged)?;
                let file = staged.join("node.toml");
                files::write(&file, deployment.next_text()?)?;
                let (path, mode) = if case == "closed configuration" {
                    (file, 0o600)
                } else {
                    (staged, 0o700)
                };
                fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
            }
            "linked configuration" => std::os::unix::fs::symlink(
                &deployment.spec,
                deployment
                    .root
                    .path("nodespecs")
                    .join(deployment.next_spec()?),
            )?,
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
        if !["first rollback", "no configuration"].contains(&case) {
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
    deployment.assert_planned(&state, "unready")?;
    deployment.assert_active(&deployment.new, "unready")
}

#[tokio::test]
async fn a_launch_refused_after_the_switch_reports_the_switch() -> Result<(), WireError> {
    let deployment = Deployment::new()?;
    let (bench, host) = (&deployment.bench, &deployment.host);
    let mut state = bench.open()?;
    let arguments = arguments(bench, &deployment.new, "forward")?;
    let wire = deployment.wire(&state, arguments, false)?;
    host.fail.set(Some("advance"));
    let receipt = result(bench.send(&mut state, host, &wire).await)?;
    assert_eq!(receipt.status, HostReceiptStatus::Failed);
    assert_eq!(
        (receipt.state, receipt.safe_point),
        (HostState::Stopped, HostSafePoint::AfterSwitch)
    );
    assert_eq!(host.effects(), ["stop"]);
    let effect = serde_json::to_value(&last(&state)?.effect)?;
    assert_eq!(
        effect["Halted"]["release"]["current"],
        json!(deployment.new)
    );
    deployment.assert_active(&deployment.new, "refused launch")?;
    drop(state);
    bench.open().map(drop)
}

/// Only the release link moved. The journal must name both pairs.
#[tokio::test(start_paused = true)]
async fn an_interruption_between_the_links_keeps_both_pairs() -> Result<(), WireError> {
    for case in ["failure", "crash"] {
        let deployment = Deployment::new()?;
        let (bench, host) = (&deployment.bench, &deployment.host);
        let mut state = bench.open()?;
        let arguments = arguments(bench, &deployment.new, "forward")?;
        let wire = deployment.wire(&state, arguments, false)?;
        if case == "failure" {
            files::write(deployment.root.path("activation/.fail-second-rename"), b"")?;
        } else {
            // The journal of a supervisor that died after the exit, with the
            // first link moved as a crash between the renames leaves it.
            host.crash.set(Some("after-stop"));
            state = bench.crash(state, host, &wire).await?;
            host.crash.set(None);
            let link = deployment.root.path("activation/current");
            fs::remove_file(&link)?;
            std::os::unix::fs::symlink(format!("../releases/{}", deployment.new), link)?;
        }
        let receipt = result(bench.send(&mut state, host, &wire).await)?;
        assert_eq!(
            (receipt.state, receipt.safe_point),
            (HostState::Reconciling, HostSafePoint::AfterSave),
            "{case}"
        );
        assert_eq!(host.effects(), ["stop"], "{case}");
        assert_eq!(
            deployment.root.selected("current")?,
            Path::new("../releases").join(&deployment.new),
            "{case}"
        );
        assert_eq!(
            deployment.root.selected("nodespec")?,
            Path::new("../nodespecs").join(&deployment.spec),
            "{case}"
        );
        deployment.assert_planned(&state, case)?;
        drop(state);
        deployment.assert_planned(&bench.open()?, case)?;
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn a_crash_during_deploy_never_repeats_an_effect() -> Result<(), WireError> {
    for (crash, safe_point, effects, switched) in [
        ("before-stop", HostSafePoint::AfterSave, &[][..], false),
        ("after-stop", HostSafePoint::AfterSave, &["stop"], false),
        (
            "after-advance",
            HostSafePoint::AfterSwitch,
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
        deployment.assert_planned(&state, crash)?;
        deployment.assert_active(active, crash)?;
    }
    Ok(())
}

#[tokio::test]
async fn deploy_refuses_pins_that_do_not_replace_exactly_the_content() -> Result<(), WireError> {
    let good = pins("two", 20);
    for (case, next) in [
        ("empty", String::new()),
        ("missing pin", good.replace("start_y = 20\n", "")),
        (
            "other type",
            good.replace("start_x = 20", "start_x = \"20\""),
        ),
        ("map revision", good.replacen(&hex(b"two"), "map two", 1)),
        ("content revision", good.replacen("\"two\"", "\"two/1\"", 1)),
        ("empty revision", good.replace("world-two", "")),
        ("long revision", good.replace("project-1", &"p".repeat(129))),
        ("schema", good.replace("schema-1", "schema 1")),
        (
            "digest",
            good.replace(
                &format!("\ndigest = \"{}", hex(b"two")),
                &format!("\ndigest = \"{}", hex(b"two").to_uppercase()),
            ),
        ),
        ("floor", good.replace("start_floor = 7", "start_floor = 16")),
        (
            "deep floor",
            good.replace("start_floor = 7", "start_floor = -16"),
        ),
        ("x", good.replace("start_x = 20", "start_x = 65536")),
        ("y", good.replace("start_y = 20", "start_y = -1")),
        ("production", format!("{good}production = true\n")),
        ("path", format!("{good}path = \"/other\"\n")),
        ("tuning", format!("{good}[listener]\nmax_connections = 1\n")),
        (
            "no bundle",
            good.split("[world_bundle]").next().ok_or("pins")?.into(),
        ),
        ("not toml", "[readiness".into()),
    ] {
        assert_ne!(next, good, "{case}");
        let deployment = Deployment::with_pins(&next)?;
        let (bench, host) = (&deployment.bench, &deployment.host);
        let mut state = bench.open()?;
        let arguments = arguments(bench, &deployment.new, "forward")?;
        for dry_run in [true, false] {
            let wire = deployment.wire(&state, arguments.clone(), dry_run)?;
            let receipt = result(bench.send(&mut state, host, &wire).await)?;
            assert_eq!(receipt.error, Some(HostError::PreconditionFailed), "{case}");
        }
        assert!(host.effects().is_empty(), "{case}");
        deployment.assert_active(&deployment.old, case)?;
    }
    Ok(())
}

#[tokio::test]
async fn deploy_with_the_same_content_keeps_the_selected_configuration() -> Result<(), WireError> {
    let deployment = Deployment::with_pins(&pins("one", 10))?;
    let (bench, host) = (&deployment.bench, &deployment.host);
    let mut state = bench.open()?;
    let arguments = arguments(bench, &deployment.new, "forward")?;
    let wire = deployment.wire(&state, arguments, false)?;
    let receipt = result(bench.send(&mut state, host, &wire).await)?;
    assert_eq!(receipt.status, HostReceiptStatus::Succeeded);
    assert_eq!(
        deployment.root.selected("current")?,
        Path::new("../releases").join(&deployment.new)
    );
    assert_eq!(
        deployment.root.selected("nodespec")?,
        Path::new("../nodespecs").join(&deployment.spec)
    );
    assert_eq!(fs::read_dir(deployment.root.path("nodespecs"))?.count(), 1);
    Ok(())
}

fn undrained(bench: &Bench, package: &str, mode: &str) -> Result<serde_json::Value, WireError> {
    let mut arguments = arguments(bench, package, mode)?;
    arguments["drain_receipt"] = json!(null);
    Ok(arguments)
}

/// The new release was selected, but its node never became ready.
#[tokio::test(start_paused = true)]
async fn a_release_that_does_not_start_is_rolled_back_after_the_incident_is_cleared()
-> Result<(), WireError> {
    let deployment = Deployment::new()?;
    let (bench, host) = (&deployment.bench, &deployment.host);
    let mut state = bench.open()?;
    let forward = arguments(bench, &deployment.new, "forward")?;
    let wire = deployment.wire(&state, forward, false)?;
    host.fail.set(Some("readiness"));
    let receipt = result(bench.send(&mut state, host, &wire).await)?;
    assert_eq!(receipt.state, HostState::Reconciling);
    let incident = last(&state)?.accepted.audit_id.clone();
    host.fail.set(None);
    host.unit.replace(UnitState::Failed);
    // The failed start used launch-2, and a launch is good for one start.
    host.next.replace(Some("launch-3".into()));

    let rollback = undrained(bench, &deployment.old, "rollback")?;
    let wire = deployment.wire(&state, rollback.clone(), false)?;
    let outcome = bench.send(&mut state, host, &wire).await;
    assert!(
        matches!(outcome, Err(Refusal::Host(HostError::PreconditionFailed))),
        "open incident: {outcome:?}"
    );
    let evidence = bench
        .preview(&mut state, host, "status", &json!({}))
        .await?;
    let clear = json!({
        "reconciliation_id": incident, "evidence_digest": evidence.expected_revision
    });
    let wire = bench
        .previewed(&mut state, host, "clear-reconciliation", clear)
        .await?;
    result(bench.send(&mut state, host, &wire).await)?;

    let effects = host.effects().len();
    let preview = deployment.wire(&state, rollback.clone(), true)?;
    let receipt = result(bench.send(&mut state, host, &preview).await)?;
    assert!(receipt.impact.is_some(), "{:?}", receipt.error);
    deployment.assert_active(&deployment.new, "preview")?;
    let wire = deployment.wire(&state, rollback, false)?;
    let receipt = result(bench.send(&mut state, host, &wire).await)?;
    assert_eq!(
        (receipt.status, receipt.state, receipt.safe_point),
        (
            HostReceiptStatus::Succeeded,
            HostState::Running,
            HostSafePoint::AfterSwitch
        ),
        "{:?}",
        receipt.error
    );
    assert_eq!(host.effects()[effects..], ["advance", "start"]);
    assert_eq!(
        deployment.root.selected("current")?,
        Path::new("../releases").join(&deployment.old)
    );
    assert_eq!(
        deployment.root.selected("launch")?,
        Path::new("../launches/launch-3")
    );
    // The values return. The file is rewritten, so its digest differs.
    assert_eq!(
        deployment.active_spec()?.parse::<toml::Table>()?,
        spec(&pins("one", 10)).parse::<toml::Table>()?
    );
    let effect = serde_json::to_value(&last(&state)?.effect)?;
    assert_eq!(effect["Transitioned"]["stop"], json!(null));
    assert_eq!(
        effect["Transitioned"]["release"]["current"],
        json!(deployment.old)
    );

    drop(state);
    let mut state = bench.open()?;
    let replay = result(bench.send(&mut state, host, &wire).await)?;
    assert_eq!(
        serde_json::to_value(replay)?,
        serde_json::to_value(receipt)?
    );
    assert_eq!(host.effects().len(), effects + 2);
    Ok(())
}

#[tokio::test]
async fn a_stopped_rollback_uses_an_unused_launch_without_advancing() -> Result<(), WireError> {
    let deployment = Deployment::new()?;
    let (bench, host) = (&deployment.bench, &deployment.host);
    host.unit.replace(UnitState::Stopped);
    host.launch.set("available");
    host.next.replace(None);
    let mut state = bench.open()?;
    let rollback = undrained(bench, &deployment.new, "rollback")?;
    let wire = deployment.wire(&state, rollback, false)?;
    let receipt = result(bench.send(&mut state, host, &wire).await)?;
    assert_eq!(receipt.state, HostState::Running, "{:?}", receipt.error);
    assert_eq!(host.effects(), ["start"]);
    deployment.assert_active(&deployment.new, "unused launch")
}

#[tokio::test]
async fn only_a_rollback_of_a_stopped_unit_needs_no_drain_receipt() -> Result<(), WireError> {
    let deployment = Deployment::new()?;
    let (bench, host) = (&deployment.bench, &deployment.host);
    let mut state = bench.open()?;
    host.unit.replace(UnitState::Stopped);
    let forward = undrained(bench, &deployment.new, "forward")?;
    let wire = deployment.wire(&state, forward, false)?;
    let outcome = bench.send(&mut state, host, &wire).await;
    assert!(
        matches!(outcome, Err(Refusal::Host(HostError::InvalidParams))),
        "{outcome:?}"
    );
    assert_eq!(host.reads.get(), 0);

    let rollback = undrained(bench, &deployment.new, "rollback")?;
    let drained = arguments(bench, &deployment.new, "rollback")?;
    for (case, unit, arguments, next) in [
        (
            "running",
            UnitState::Running("invocation-1".into()),
            &rollback,
            Some("launch-2"),
        ),
        ("unknown", UnitState::Unknown, &rollback, Some("launch-2")),
        (
            "receipt of a stopped unit",
            UnitState::Stopped,
            &drained,
            Some("launch-2"),
        ),
        ("no successor", UnitState::Stopped, &rollback, None),
        (
            "unstaged successor",
            UnitState::Stopped,
            &rollback,
            Some("launch-9"),
        ),
    ] {
        host.unit.replace(unit);
        host.launch.set("registered");
        host.next.replace(next.map(Into::into));
        for dry_run in [true, false] {
            let wire = deployment.wire(&state, arguments.clone(), dry_run)?;
            let receipt = result(bench.send(&mut state, host, &wire).await)?;
            assert_eq!(receipt.error, Some(HostError::PreconditionFailed), "{case}");
        }
        assert!(host.effects().is_empty(), "{case}");
        deployment.assert_active(&deployment.old, case)?;
    }
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn an_interrupted_stopped_rollback_requires_reconciliation() -> Result<(), WireError> {
    for (crash, effects) in [
        ("after-advance", &["advance"][..]),
        ("after-start", &["advance", "start"]),
    ] {
        let deployment = Deployment::new()?;
        let (bench, host) = (&deployment.bench, &deployment.host);
        host.unit.replace(UnitState::Stopped);
        host.launch.set("consumed");
        let state = bench.open()?;
        let rollback = undrained(bench, &deployment.new, "rollback")?;
        let wire = deployment.wire(&state, rollback, false)?;
        host.crash.set(Some(crash));
        let mut state = bench.crash(state, host, &wire).await?;
        host.crash.set(None);
        let receipt = result(bench.send(&mut state, host, &wire).await)?;
        assert_eq!(receipt.state, HostState::Reconciling, "{crash}");
        assert_eq!(host.effects(), effects, "{crash}");
        deployment.assert_active(&deployment.new, crash)?;
    }
    Ok(())
}
