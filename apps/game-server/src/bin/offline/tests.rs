use super::*;
use crate::DatabaseConfig;
use oteryn_admin_contracts::{NodeReceipt, NodeResult, WorldState, WorldStateResult};
use std::cell::RefCell;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

struct StateDirectory(PathBuf);

impl StateDirectory {
    fn create() -> Result<Self, Box<dyn std::error::Error>> {
        let suffix = uuid_text(&uuid_v7().map_err(|_| "randomness")?);
        let path = std::env::temp_dir().join(format!("oteryn-offline-{suffix}"));
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }

    fn open(&self, path: &Path, uid: u32) -> Result<OwnedFd, FileError> {
        // A sandbox may remap ownership of /. These tests exercise publication
        // using the fixture's held directory, after the production path check.
        assert_eq!(path, self.0);
        assert_eq!(uid, secure_file::effective_uid());
        use rustix::fs::{Mode, OFlags, open};
        open(
            path,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| FileError::Unavailable)
    }
}

impl Drop for StateDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config(state: &Path) -> Result<OpsConfig, Box<dyn std::error::Error>> {
    let document = format!(
        r#"offline_deployment = "staging:0193f0c2-0000-7000-8000-000000000009"
[operator]
state_directory = "{}"
service_uid = 990
[database]
transport_ip = "127.0.0.1"
port = 5432
tls_server_name = "db.internal"
database = "oteryn"
username = "control_login"
password_file = "/etc/oteryn/ops/pg-password"
root_ca_file = "/etc/oteryn/ops/db-ca.pem"
holder_slot = 1
[character]
fence_directory = "/var/lib/oteryn/character-fence"
authority_scope_id = "character-primary"
issuer_identity = "game-ops"
"#,
        state.display()
    );
    Ok(OpsConfig::parse(document.as_bytes())?)
}

#[tokio::test]
async fn offline_cli_retains_request_before_submit_and_reuses_its_identity()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = StateDirectory::create()?;
    let retained_file = directory.0.join("request");
    let config = config(&directory.0)?;
    let uid = secure_file::effective_uid();
    let world = uuid_text(&uuid_v7().map_err(|_| "randomness")?);
    let args = |reason: &str| {
        Arguments::parse(
            [
                "offline",
                "world",
                "maintenance-set",
                "--world",
                &world,
                "--expected-revision",
                "0",
                "--reason",
                reason,
                "--request",
                "request",
            ]
            .map(str::to_owned)
            .to_vec(),
        )
        .map_err(|error| error.to_string())
    };
    let issued = RefCell::new(None);
    let first = execute(
        &config,
        uid,
        args("recover world")?,
        |path, uid| directory.open(path, uid),
        async |request| {
            let bytes =
                std::fs::read(&retained_file).map_err(|err| Failure::Input(err.to_string()))?;
            let retained: WorldRequest =
                serde_json::from_slice(&bytes).map_err(|err| Failure::Input(err.to_string()))?;
            assert_eq!(&retained, request);
            assert_eq!(retained.operator, "control_login");
            assert_eq!(retained.reason, "recover world");
            assert_eq!(retained.world_id, world);
            assert_eq!(
                retained.action,
                WorldAction::Maintenance {
                    enabled: true,
                    expected_revision: "0".into()
                }
            );
            issued.replace(Some(retained));
            Err(Failure::Ambiguous("lost acknowledgement".into()))
        },
    )
    .await;
    assert!(matches!(first, Err(Failure::Ambiguous(_))), "{first:?}");

    let mismatched = execute(
        &config,
        uid,
        args("different reason")?,
        |path, uid| directory.open(path, uid),
        async |_| Err(Failure::Unavailable("unexpected submission".into())),
    )
    .await;
    assert!(matches!(mismatched, Err(Failure::Input(_))));

    let replay = execute(
        &config,
        uid,
        args("recover world")?,
        |path, uid| directory.open(path, uid),
        async |request| {
            assert_eq!(issued.borrow().as_ref(), Some(request));
            Ok(Committed::Maintenance(Box::new(NodeReceipt {
                operation_id: request.operation_id.clone(),
                request_id: request.operation_id.clone(),
                ledger_id: request.operation_id.clone(),
                completed_at: "2026-12-07T00:01:00Z".into(),
                preview: None,
                preview_revision: None,
                result: NodeResult::WorldStateSet(WorldStateResult {
                    previous_state: WorldState::Open,
                    state: WorldState::Maintenance,
                    sessions_kicked: 0,
                }),
            })))
        },
    )
    .await;
    assert!(matches!(replay, Ok(Committed::Maintenance(_))));
    Ok(())
}

#[tokio::test]
async fn offline_cli_reports_invalid_action_before_connecting()
-> Result<(), Box<dyn std::error::Error>> {
    let config = config(Path::new("/nonexistent/oteryn-offline-test"))?;
    let args = Arguments::parse(vec!["offline".into(), "unknown".into()])
        .map_err(|error| error.to_string())?;
    let result = super::super::dispatch(config, 0, args, async |_: &DatabaseConfig| {
        Err(Failure::Unavailable("unexpected connection".into()))
    })
    .await;
    assert!(matches!(result, Err(Failure::Usage(_))), "{result:?}");
    Ok(())
}

#[tokio::test]
async fn offline_cli_clear_and_status_prepare_distinct_requests()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = StateDirectory::create()?;
    let config = config(&directory.0)?;
    let world = uuid_text(&uuid_v7().map_err(|_| "randomness")?);
    let revision = uuid_text(&uuid_v7().map_err(|_| "randomness")?);
    let uid = secure_file::effective_uid();
    for (name, command, expected) in [
        (
            "clear",
            vec![
                "offline",
                "world",
                "maintenance-clear",
                "--expected-revision",
                &revision,
            ],
            WorldAction::Maintenance {
                enabled: false,
                expected_revision: revision.clone(),
            },
        ),
        ("status", vec!["offline", "status"], WorldAction::Status),
    ] {
        let args = Arguments::parse(
            command
                .into_iter()
                .chain([
                    "--world",
                    &world,
                    "--reason",
                    "emergency recovery",
                    "--request",
                    name,
                ])
                .map(str::to_owned)
                .collect(),
        )
        .map_err(|error| error.to_string())?;
        let retained = directory.0.join(name);
        let outcome = execute(
            &config,
            uid,
            args,
            |path, uid| directory.open(path, uid),
            async |request| {
                assert_eq!(request.action, expected);
                let bytes =
                    std::fs::read(&retained).map_err(|error| Failure::Input(error.to_string()))?;
                let persisted: WorldRequest = serde_json::from_slice(&bytes)
                    .map_err(|error| Failure::Input(error.to_string()))?;
                assert_eq!(&persisted, request);
                Err(Failure::Unavailable("test owner unavailable".into()))
            },
        )
        .await;
        assert!(
            matches!(&outcome, Err(Failure::Unavailable(detail)) if detail == "test owner unavailable"),
            "{outcome:?}",
        );
    }
    Ok(())
}

#[tokio::test]
async fn offline_cli_refuses_unvalidated_state_before_connecting()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = StateDirectory::create()?;
    let config = config(&directory.0.join("missing"))?;
    let world = uuid_text(&uuid_v7().map_err(|_| "randomness")?);
    let args = Arguments::parse(
        [
            "offline",
            "status",
            "--world",
            &world,
            "--reason",
            "incident status",
            "--request",
            "report",
        ]
        .map(str::to_owned)
        .to_vec(),
    )
    .map_err(|error| error.to_string())?;
    let outcome = super::super::dispatch(
        config,
        secure_file::effective_uid(),
        args,
        async |_: &DatabaseConfig| Err(Failure::Unavailable("unexpected connection".into())),
    )
    .await;
    assert!(
        matches!(&outcome, Err(Failure::Input(detail)) if detail.starts_with("operator.state_directory:")),
        "{outcome:?}"
    );
    assert!(!directory.0.join("report").exists());
    Ok(())
}

#[tokio::test]
async fn offline_cli_retains_character_and_sanction_selectors_before_issuing()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = StateDirectory::create()?;
    let config = config(&directory.0)?;
    let world = uuid_text(&uuid_v7().map_err(|_| "randomness")?);
    let target = uuid_text(&uuid_v7().map_err(|_| "randomness")?);
    let session = uuid_text(&uuid_v7().map_err(|_| "randomness")?);
    let digest = "ab".repeat(32);
    let recovery_event = "cd".repeat(16);
    let cases = [
        (
            "kick",
            vec![
                "character",
                "kick-release",
                "--character",
                &target,
                "--session",
                &session,
                "--generation",
                "2",
            ],
        ),
        (
            "logout",
            vec![
                "character",
                "force-logout",
                "--character",
                &target,
                "--session",
                &session,
                "--generation",
                "2",
            ],
        ),
        (
            "temple",
            vec![
                "character",
                "relocate-temple",
                "--character",
                &target,
                "--channel",
                &session,
                "--character-revision",
                "7",
                "--lease-generation",
                "2",
                "--write-sequence",
                "3",
                "--node-config",
                "/etc/game-node.toml",
                "--bundle-digest",
                &digest,
                "--recovery-event",
                &recovery_event,
            ],
        ),
        (
            "ban",
            vec![
                "sanction",
                "apply",
                "--profile",
                "ban-character",
                "--character",
                &target,
                "--stream",
                &session,
                "--revision",
                "1",
                "--effective-ms",
                "1000",
            ],
        ),
        (
            "revoke",
            vec![
                "sanction",
                "revoke",
                "--profile",
                "ban-character",
                "--character",
                &target,
                "--stream",
                &session,
                "--revision",
                "2",
                "--prior",
                "1",
            ],
        ),
    ];
    for (file, command) in cases {
        let args = Arguments::parse(
            std::iter::once("offline")
                .chain(command)
                .chain(["--world", &world, "--reason", "incident", "--request", file])
                .map(str::to_owned)
                .collect(),
        )
        .map_err(|error| error.to_string())?;
        let outcome = execute(
            &config,
            secure_file::effective_uid(),
            args,
            |path, uid| directory.open(path, uid),
            async |request| {
                let bytes = std::fs::read(directory.0.join(file))
                    .map_err(|error| Failure::Input(error.to_string()))?;
                let retained: WorldRequest = serde_json::from_slice(&bytes)
                    .map_err(|error| Failure::Input(error.to_string()))?;
                assert_eq!(&retained, request);
                assert_eq!(retained.world_id, world);
                assert_eq!(retained.reason, "incident");
                match &retained.action {
                    WorldAction::Logout { request } => {
                        assert_eq!(request.require_kick, file == "kick");
                        assert_eq!(request.session, session);
                        assert_eq!(request.generation, 2);
                    }
                    WorldAction::Relocate { request } => {
                        assert_eq!(request.channel, session);
                        assert_eq!(request.character_revision, 7);
                        assert_eq!(request.lease_generation, 2);
                        assert_eq!(request.write_sequence, 3);
                        assert_eq!(request.recovery_event, recovery_event);
                    }
                    WorldAction::Sanction { decision } => {
                        assert_eq!(decision.stream, session);
                        assert_eq!(
                            decision.prior,
                            if file == "revoke" { Some(1) } else { None }
                        );
                    }
                    _ => return Err(Failure::Input("unexpected offline action".into())),
                }
                Err(Failure::Unavailable("owner reached".into()))
            },
        )
        .await;
        assert!(
            matches!(&outcome, Err(Failure::Unavailable(value)) if value == "owner reached"),
            "{outcome:?}"
        );
    }
    Ok(())
}

#[test]
fn offline_cli_refuses_platform_owned_account_bans() -> Result<(), Box<dyn std::error::Error>> {
    for (verb, window) in [("apply", "--effective-ms"), ("revoke", "--prior")] {
        let mut arguments = Arguments::parse(
            [
                "offline",
                "sanction",
                verb,
                "--profile",
                "ban-account",
                "--account",
                "019a5620-0000-7000-8000-000000000030",
                "--stream",
                "019a5620-0000-7000-8000-000000000031",
                "--revision",
                "2",
                window,
                "1",
            ]
            .map(str::to_owned)
            .to_vec(),
        )
        .map_err(|_| "valid argument syntax")?;
        assert!(matches!(
            commands::parse(&mut arguments),
            Err(Failure::Usage(
                "account bans are Platform-owned; use the enforcement stream"
            ))
        ));
    }
    Ok(())
}

#[tokio::test]
async fn offline_cli_refuses_production_before_retaining_a_request()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = StateDirectory::create()?;
    let mut config = config(&directory.0)?;
    config.offline_deployment = Some("production:0193f0c2-0000-7000-8000-000000000009".into());
    let args = Arguments::parse(
        [
            "offline",
            "world",
            "maintenance-set",
            "--world",
            "0193f0c2-0000-7000-8000-000000000001",
            "--expected-revision",
            "0",
            "--reason",
            "production fixture",
            "--request",
            "request",
        ]
        .map(str::to_owned)
        .to_vec(),
    )
    .map_err(|error| error.to_string())?;
    let outcome = execute(
        &config,
        secure_file::effective_uid(),
        args,
        |path, uid| directory.open(path, uid),
        async |_| {
            Err(Failure::Unavailable(
                "offline submission was reached".into(),
            ))
        },
    )
    .await;
    assert!(
        matches!(outcome, Err(Failure::Rejected(reason)) if reason == "NotIssued: offline production is disabled")
    );
    assert!(!directory.0.join("request").try_exists()?);
    Ok(())
}
