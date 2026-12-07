use super::*;
use offline_admin::WorldReport;
use oteryn_admin_contracts::WorldState;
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
}

impl Drop for StateDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config(state: &Path) -> Result<OpsConfig, Box<dyn std::error::Error>> {
    let document = format!(
        r#"[operator]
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
    let first = execute(&config, uid, args("recover world")?, async |request| {
        let bytes = std::fs::read(&retained_file).map_err(|err| Failure::Input(err.to_string()))?;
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
    })
    .await;
    assert!(matches!(first, Err(Failure::Ambiguous(_))));

    let mismatched = execute(&config, uid, args("different reason")?, async |_| {
        Err(Failure::Unavailable("unexpected submission".into()))
    })
    .await;
    assert!(matches!(mismatched, Err(Failure::Input(_))));

    let replay = execute(&config, uid, args("recover world")?, async |request| {
        assert_eq!(issued.borrow().as_ref(), Some(request));
        Ok(Committed::Status(WorldReport {
            operation_id: request.operation_id.clone(),
            world_id: request.world_id.clone(),
            state: WorldState::Maintenance,
            revision: None,
        }))
    })
    .await;
    assert!(matches!(replay, Ok(Committed::Status(_))));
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
