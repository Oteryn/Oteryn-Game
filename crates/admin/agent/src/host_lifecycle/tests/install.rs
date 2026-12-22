//! Node configuration and transport certificate installation.

use super::transitions::{Bench, Host, NodeRoot, last};
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair, PublicKeyData};
use sha2::{Digest, Sha256};
use std::os::unix::fs::{PermissionsExt, symlink};

pub(super) const SPEC: &str = "[listener]\nport = 7171\nmax_connections = 64\n";
const RESIZED: &str = "[listener]\nport = 7171\nmax_connections = 128\n";
const MOVED: &str = "[listener]\nport = 9999\nmax_connections = 64\n";

pub(super) fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn pem(label: &str, der: &[u8]) -> String {
    format!(
        "-----BEGIN {label}-----\n{}\n-----END {label}-----\n",
        STANDARD.encode(der)
    )
}

/// Stage one file set beneath `kind/<digest>`.
fn stage(
    root: &NodeRoot,
    kind: &str,
    digest: &str,
    files: &[(&str, &str)],
) -> Result<(), WireError> {
    let path = root.path(kind).join(digest);
    files::create_dir_all(&path)?;
    for (name, text) in files {
        files::write(path.join(name), text)?;
        fs::set_permissions(path.join(name), fs::Permissions::from_mode(0o600))?;
    }
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

fn nodespec(root: &NodeRoot, text: &str) -> Result<String, WireError> {
    let digest = hex(text.as_bytes());
    stage(root, "nodespecs", &digest, &[("node.toml", text)])?;
    // The service account reads the configuration, unlike the certificate files.
    let staged = root.path("nodespecs").join(&digest);
    fs::set_permissions(&staged, fs::Permissions::from_mode(0o755))?;
    fs::set_permissions(staged.join("node.toml"), fs::Permissions::from_mode(0o644))?;
    Ok(digest)
}

/// A node root whose active node configuration is `SPEC`.
fn configured() -> Result<(NodeRoot, String), WireError> {
    let root = NodeRoot::new(&["launch-1", "launch-2"])?;
    let current = nodespec(&root, SPEC)?;
    symlink(
        format!("../nodespecs/{current}"),
        root.path("activation/nodespec"),
    )?;
    Ok((root, current))
}

fn resizable(root: &NodeRoot) -> Result<Option<NodeStore>, WireError> {
    let mut store = root.configured()?;
    store.nodespec_allowed_keys = vec!["listener.max_connections".into()];
    Ok(Some(store))
}

fn apply(target: &str, expected: &str) -> serde_json::Value {
    json!({ "nodespec_digest": target, "expected_revision": expected })
}

#[tokio::test]
async fn apply_nodespec_replaces_an_allowed_value_without_touching_the_unit()
-> Result<(), WireError> {
    for running in [true, false] {
        let (root, current) = configured()?;
        let target = nodespec(&root, RESIZED)?;
        let bench = Bench::new()?;
        let mut state = bench.open()?;
        let store = resizable(&root)?;
        let (host, observed) = if running {
            (Host::running(store), HostState::Running)
        } else {
            (Host::stopped(store), HostState::Stopped)
        };
        let arguments = apply(&target, &current);
        bench
            .preview(&mut state, &host, "apply-nodespec", &arguments)
            .await?;
        assert_eq!(
            root.selected("nodespec")?,
            Path::new("../nodespecs").join(&current)
        );
        let wire =
            bench.sign(bench.draft(&state, "apply-nodespec", arguments.clone(), false)?)?;
        let receipt = result(bench.send(&mut state, &host, &wire).await)?;
        assert_eq!(
            (receipt.status, receipt.state, receipt.safe_point),
            (
                HostReceiptStatus::Succeeded,
                observed,
                HostSafePoint::AfterSwitch
            )
        );
        assert_eq!(
            root.selected("nodespec")?,
            Path::new("../nodespecs").join(&target)
        );
        let effect = serde_json::to_value(&last(&state)?.effect)?;
        assert_eq!(effect["Installed"]["previous"], json!(current));
        assert_eq!(effect["Installed"]["current"], json!(target));
        assert_eq!(root.selected("launch")?, Path::new("../launches/launch-1"));
        assert!(host.effects().is_empty());

        drop(state);
        let mut reopened = bench.open()?;
        let replay = result(bench.send(&mut reopened, &host, &wire).await)?;
        assert_eq!(
            serde_json::to_value(replay)?,
            serde_json::to_value(receipt)?
        );
        // The expected revision is gone, so a new command cannot apply it again.
        let stale = bench.sign(bench.draft(&reopened, "apply-nodespec", arguments, false)?)?;
        let receipt = result(bench.send(&mut reopened, &host, &stale).await)?;
        assert_eq!(receipt.error, Some(HostError::PreconditionFailed));
    }
    Ok(())
}

#[tokio::test]
async fn apply_nodespec_refuses_anything_outside_the_installed_policy() -> Result<(), WireError> {
    for case in [
        "changed revision",
        "closed key",
        "closed policy",
        "added key",
        "dotted key",
        "unstaged",
        "damaged",
        "not toml",
        "oversized",
        "linked stage",
        "linked file",
        "writable file",
        "closed file",
        "closed directory",
        "linked activation",
        "no store",
    ] {
        let (root, current) = configured()?;
        let mut store = resizable(&root)?;
        let mut expected = current.clone();
        let mut target = nodespec(&root, RESIZED)?;
        let file = root.path("nodespecs").join(&target).join("node.toml");
        match case {
            "changed revision" => expected = "4".repeat(64),
            "closed key" => target = nodespec(&root, MOVED)?,
            "closed policy" => store = root.store()?,
            "added key" => target = nodespec(&root, &format!("{SPEC}\n[extra]\nvalue = 1\n"))?,
            "dotted key" => {
                target = nodespec(&root, &format!("\"listener.max_connections\" = 1\n{SPEC}"))?;
            }
            "unstaged" => target = "5".repeat(64),
            "damaged" => files::write(&file, MOVED)?,
            "not toml" => target = nodespec(&root, "[listener")?,
            "oversized" => {
                target = nodespec(&root, &format!("{RESIZED}#{}\n", "x".repeat(64 * 1024)))?;
            }
            "linked stage" => {
                let real = root.path("elsewhere");
                fs::rename(root.path("nodespecs").join(&target), &real)?;
                symlink(&real, root.path("nodespecs").join(&target))?;
            }
            "linked file" => {
                files::write(root.path("outside"), RESIZED)?;
                fs::remove_file(&file)?;
                symlink(root.path("outside"), &file)?;
            }
            "writable file" => fs::set_permissions(&file, fs::Permissions::from_mode(0o666))?,
            "closed file" => fs::set_permissions(&file, fs::Permissions::from_mode(0o600))?,
            "closed directory" => fs::set_permissions(
                root.path("nodespecs").join(&target),
                fs::Permissions::from_mode(0o700),
            )?,
            "linked activation" => {
                fs::rename(root.path("activation"), root.path("moved"))?;
                symlink(root.path("moved"), root.path("activation"))?;
            }
            _ => store = None,
        }
        let bench = Bench::new()?;
        let mut state = bench.open()?;
        let host = Host::running(store);
        for dry_run in [true, false] {
            let wire = bench.sign(bench.draft(
                &state,
                "apply-nodespec",
                apply(&target, &expected),
                dry_run,
            )?)?;
            let receipt = result(bench.send(&mut state, &host, &wire).await)?;
            assert_eq!(receipt.status, HostReceiptStatus::Failed, "{case}");
            assert_eq!(receipt.safe_point, HostSafePoint::BeforeEffect, "{case}");
        }
        assert_eq!(
            root.selected("nodespec")?,
            Path::new("../nodespecs").join(&current),
            "{case}"
        );
        assert!(host.effects().is_empty(), "{case}");
    }
    Ok(())
}

#[tokio::test]
async fn configuration_changes_require_a_step_up() -> Result<(), WireError> {
    let (root, current) = configured()?;
    let target = nodespec(&root, RESIZED)?;
    let bench = Bench::new()?;
    let mut state = bench.open()?;
    let host = Host::running(resizable(&root)?);
    for (verb, arguments) in [
        ("apply-nodespec", apply(&target, &current)),
        (
            "install-cert",
            json!({"certificate_digest": target, "spki_digest": target}),
        ),
    ] {
        let mut value = bench.draft(&state, verb, arguments, false)?;
        value["controls"]["step_up_at"] = json!(null);
        let outcome = bench.send(&mut state, &host, &bench.sign(value)?).await;
        assert!(
            matches!(outcome, Err(Refusal::Host(HostError::ControlMissing))),
            "{verb}: {outcome:?}"
        );
    }
    assert_eq!(host.reads.get(), 0);
    Ok(())
}

#[tokio::test]
async fn an_interrupted_installation_requires_reconciliation() -> Result<(), WireError> {
    let (root, current) = configured()?;
    let target = nodespec(&root, RESIZED)?;
    let bench = Bench::new()?;
    let state = bench.open()?;
    let host = Host::running(resizable(&root)?);
    let wire =
        bench.sign(bench.draft(&state, "apply-nodespec", apply(&target, &current), false)?)?;
    let mut state = bench.interrupt(state, &host, &wire).await?;
    let receipt = result(bench.send(&mut state, &host, &wire).await)?;
    assert_eq!(
        (receipt.state, receipt.safe_point),
        (HostState::Reconciling, HostSafePoint::BeforeEffect)
    );
    let next =
        bench.sign(bench.draft(&state, "apply-nodespec", apply(&current, &target), false)?)?;
    assert!(matches!(
        bench.send(&mut state, &host, &next).await,
        Err(Refusal::Host(HostError::PreconditionFailed))
    ));
    Ok(())
}

struct Chain {
    chain: String,
    key: String,
    spki: String,
}

impl Chain {
    fn issue(expired: bool) -> Result<Self, WireError> {
        let ca_key = KeyPair::generate()?;
        let mut ca = CertificateParams::new(Vec::new())?;
        ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let anchor = ca.self_signed(&ca_key)?;
        let issuer = Issuer::new(ca, ca_key);
        let key = KeyPair::generate()?;
        let mut leaf = CertificateParams::new(vec!["node.test".into()])?;
        if expired {
            leaf.not_before = rcgen::date_time_ymd(2020, 1, 1);
            leaf.not_after = rcgen::date_time_ymd(2021, 1, 1);
        }
        let leaf = leaf.signed_by(&key, &issuer)?;
        Ok(Self {
            chain: pem("CERTIFICATE", leaf.der()) + &pem("CERTIFICATE", anchor.der()),
            key: pem("PRIVATE KEY", &key.serialize_der()),
            spki: hex(&key.subject_public_key_info()),
        })
    }

    fn stage(&self, root: &NodeRoot) -> Result<serde_json::Value, WireError> {
        let digest = hex(self.chain.as_bytes());
        stage(
            root,
            "certificates",
            &digest,
            &[("chain.pem", &self.chain), ("key.pem", &self.key)],
        )?;
        Ok(json!({ "certificate_digest": digest, "spki_digest": self.spki }))
    }
}

#[tokio::test]
async fn install_cert_selects_validated_material_and_nothing_else() -> Result<(), WireError> {
    let (root, current) = configured()?;
    let bench = Bench::new()?;
    let mut state = bench.open()?;
    let host = Host::running(root.store()?);
    let mut previous = json!(null);
    for _ in 0..2 {
        let arguments = Chain::issue(false)?.stage(&root)?;
        let digest = arguments["certificate_digest"].clone();
        bench
            .preview(&mut state, &host, "install-cert", &arguments)
            .await?;
        let wire = bench.sign(bench.draft(&state, "install-cert", arguments, false)?)?;
        let receipt = result(bench.send(&mut state, &host, &wire).await)?;
        assert_eq!(
            (receipt.status, receipt.state, receipt.safe_point),
            (
                HostReceiptStatus::Succeeded,
                HostState::Running,
                HostSafePoint::AfterSwitch
            )
        );
        let text = digest.as_str().ok_or("digest")?;
        assert_eq!(
            root.selected("certificate")?,
            Path::new("../certificates").join(text)
        );
        let effect = serde_json::to_value(&last(&state)?.effect)?;
        assert_eq!(effect["Installed"]["previous"], previous);
        assert_eq!(effect["Installed"]["current"], digest);
        previous = digest;
        let replay = result(bench.send(&mut state, &host, &wire).await)?;
        assert_eq!(
            serde_json::to_value(replay)?,
            serde_json::to_value(receipt)?
        );
    }
    assert_eq!(
        root.selected("nodespec")?,
        Path::new("../nodespecs").join(current)
    );
    assert!(host.effects().is_empty());
    Ok(())
}

#[tokio::test]
async fn install_cert_refuses_unusable_material() -> Result<(), WireError> {
    for case in [
        "unstaged",
        "other spki",
        "other key",
        "expired",
        "unchained",
        "not pem",
        "damaged",
        "readable key",
        "linked key",
        "no store",
    ] {
        let (root, _) = configured()?;
        let mut chain = Chain::issue(case == "expired")?;
        match case {
            "other key" => chain.key = Chain::issue(false)?.key,
            "unchained" => {
                let other = Chain::issue(false)?.chain;
                let end = "-----END CERTIFICATE-----\n";
                let leaf = chain.chain.split(end).next().ok_or("leaf")?.to_owned();
                let anchor = other.split(end).nth(1).ok_or("anchor")?;
                chain.chain = format!("{leaf}{end}{anchor}{end}");
            }
            "not pem" => chain.chain = "certificate".into(),
            _ => {}
        }
        let mut arguments = chain.stage(&root)?;
        let digest = arguments["certificate_digest"]
            .as_str()
            .ok_or("digest")?
            .to_owned();
        let staged = root.path("certificates").join(&digest);
        let mut store = root.store()?;
        match case {
            "unstaged" => arguments["certificate_digest"] = json!("5".repeat(64)),
            "other spki" => arguments["spki_digest"] = json!("5".repeat(64)),
            "damaged" => files::write(staged.join("chain.pem"), Chain::issue(false)?.chain)?,
            "readable key" => {
                fs::set_permissions(staged.join("key.pem"), fs::Permissions::from_mode(0o644))?;
            }
            "linked key" => {
                fs::rename(staged.join("key.pem"), root.path("key.pem"))?;
                symlink(root.path("key.pem"), staged.join("key.pem"))?;
            }
            "no store" => store = None,
            _ => {}
        }
        let bench = Bench::new()?;
        let mut state = bench.open()?;
        let host = Host::running(store);
        for dry_run in [true, false] {
            let wire =
                bench.sign(bench.draft(&state, "install-cert", arguments.clone(), dry_run)?)?;
            let receipt = result(bench.send(&mut state, &host, &wire).await)?;
            assert_eq!(receipt.error, Some(HostError::PreconditionFailed), "{case}");
        }
        assert!(root.selected("certificate").is_err(), "{case}");
    }
    Ok(())
}
