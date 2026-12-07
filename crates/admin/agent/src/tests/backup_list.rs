use super::*;
use crate::policy::OperationPolicy;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) fn code(error: ErrorCode) -> String {
    format!("{error:?}")
}

const OPERATION: &str = "db.backup.list";
const VECTOR: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g7/db.backup.list-valid.json"
);
const INVALID_VECTOR: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g7/db.backup.list-invalid.json"
);
const CATALOG: &str = include_str!(
    "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g7/db.backup.list.result.json"
);

pub(super) struct CatalogDirectory(PathBuf);

impl CatalogDirectory {
    pub(super) fn new() -> Result<Self, WireError> {
        let directory = std::env::temp_dir().join(format!("adm-g7-{}", uuid::Uuid::now_v7()));
        fs::create_dir(&directory)?;
        let directory = Self(directory);
        fs::write(directory.catalog(), CATALOG)?;
        Ok(directory)
    }

    pub(super) fn catalog(&self) -> PathBuf {
        self.0.join("inventory.json")
    }
}

impl Drop for CatalogDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn list_request() -> Result<Request, WireError> {
    Ok(serde_json::from_value(
        parse_json(VECTOR.as_bytes())?["request"].clone(),
    )?)
}

pub(super) fn enable(
    config: &mut crate::config::Config,
    policy: &mut Policy,
    catalog: &Path,
) -> Result<(), WireError> {
    let source = format!(
        r#"
agent_id="test-agent"
platform_endpoint="https://platform.example/"
mtls_certificate_path="cert.pem"
mtls_private_key_path="key.pem"
mtls_ca_path="ca.pem"
signing_key_path="signing.key"
policy_file_path="policy.toml"
db_url_env_name="ADMIN_TEST_DB_URL"
owner_epoch=1
worlds=["w-antica"]
nodes=["node-1"]
build_revision="test-build"
[backup_inventory]
catalog_path={}
"#,
        json!(catalog)
    );
    *config = crate::config::Config::parse(&source)?;
    policy.operations.insert(
        OPERATION.into(),
        OperationPolicy {
            min_risk_class: RiskClass::R0,
            allowed_permissions: ["game.db.read".into()].into(),
            worlds: Default::default(),
        },
    );
    Ok(())
}

#[tokio::test]
async fn backup_list_requires_local_inventory_and_global_policy() -> Result<(), WireError> {
    let mut agent = channel::agent()?;
    let mut request = list_request()?;
    let response = agent.process(&request).await.map_err(code)?;
    assert_eq!(
        response.error.ok_or("missing disabled refusal")?.code,
        ErrorCode::AdmUnknownOperation
    );

    let directory = CatalogDirectory::new()?;
    enable(&mut agent.config, &mut agent.policy, &directory.catalog())?;
    request.actor.permission = "game.ops.read".into();
    resign(&mut request)?;
    let response = agent.process(&request).await.map_err(code)?;
    assert_eq!(
        response.error.ok_or("missing permission refusal")?.code,
        ErrorCode::AdmForbidden
    );

    agent
        .policy
        .operations
        .get_mut(OPERATION)
        .ok_or("missing policy")?
        .worlds
        .insert("w-antica".into());
    let response = agent.process(&list_request()?).await.map_err(code)?;
    assert_eq!(
        response.error.ok_or("missing scope refusal")?.code,
        ErrorCode::AdmUnknownOperation
    );
    Ok(())
}

#[tokio::test]
async fn backup_list_returns_signed_inventory_and_replays_only_the_bound_read()
-> Result<(), WireError> {
    let directory = CatalogDirectory::new()?;
    let mut agent = channel::agent()?;
    enable(&mut agent.config, &mut agent.policy, &directory.catalog())?;
    let mut request = list_request()?;
    let response = agent.process(&request).await.map_err(code)?;
    assert_eq!(response.status, Status::Succeeded);
    assert_eq!(
        serde_json::to_value(&response.result)?,
        parse_json(CATALOG.as_bytes())?
    );
    assert!(response.dry_run_preview.is_none());
    verify_signature(
        &response,
        &response.signature,
        &agent.signing_key.verifying_key(),
    )?;

    let duplicate = agent.process(&request).await.map_err(code)?;
    assert_eq!(
        duplicate.error.ok_or("missing nonce refusal")?.code,
        ErrorCode::AdmReplay
    );

    fs::write(
        directory.catalog(),
        b"{\"published_at\":\"2026-11-05T11:55:00Z\",\"backups\":[]}",
    )?;
    request.nonce = URL_SAFE_NO_PAD.encode([31; 16]);
    resign(&mut request)?;
    let replay = agent.process(&request).await.map_err(code)?;
    assert_eq!(
        serde_json::to_value(replay)?,
        serde_json::to_value(response)?
    );

    request.nonce = URL_SAFE_NO_PAD.encode([32; 16]);
    request.params = json!({"limit": 1});
    resign(&mut request)?;
    let conflict = agent.process(&request).await.map_err(code)?;
    assert_eq!(
        conflict.error.ok_or("missing conflict refusal")?.code,
        ErrorCode::AdmIdempotencyConflict
    );

    request.params = json!({"limit": 2});
    request.expires_at = "2026-11-05T12:00:00Z".into();
    resign(&mut request)?;
    let expired = agent.process(&request).await.map_err(code)?;
    assert_eq!(expired.status, Status::Expired);
    assert_eq!(
        expired.error.ok_or("missing expiry refusal")?.code,
        ErrorCode::AdmExpired
    );
    Ok(())
}

#[tokio::test]
async fn backup_list_rejects_untrusted_input_and_unreadable_catalog() -> Result<(), WireError> {
    let directory = CatalogDirectory::new()?;
    let mut agent = channel::agent()?;
    enable(&mut agent.config, &mut agent.policy, &directory.catalog())?;
    let invalid: Request =
        serde_json::from_value(parse_json(INVALID_VECTOR.as_bytes())?["request"].clone())?;
    let response = agent.process(&invalid).await.map_err(code)?;
    assert_eq!(
        response.error.ok_or("missing input refusal")?.code,
        ErrorCode::AdmInvalidParams
    );

    let mut request = list_request()?;
    for (nonce, params, dry_run, world_id) in [
        (40, json!({"limit": 0}), false, None),
        (41, json!({"limit": 101}), false, None),
        (42, json!({"limit": 1}), true, None),
        (
            43,
            json!({"limit": 1,"preview_digest":"stale"}),
            false,
            None,
        ),
        (44, json!({"limit": 1}), false, Some("w-antica".into())),
    ] {
        request.nonce = URL_SAFE_NO_PAD.encode([nonce; 16]);
        request.params = params;
        request.dry_run = dry_run;
        request.target.world_id = world_id;
        resign(&mut request)?;
        let response = agent.process(&request).await.map_err(code)?;
        let error = response.error.ok_or("missing closed request refusal")?;
        assert_eq!(error.code, ErrorCode::AdmInvalidParams);
        assert!(!error.retryable);
        assert!(response.result.is_none());
    }

    request = list_request()?;
    request.params = json!({"limit": 1});
    request.nonce = URL_SAFE_NO_PAD.encode([45; 16]);
    resign(&mut request)?;
    let response = agent.process(&request).await.map_err(code)?;
    let expected = parse_json(CATALOG.as_bytes())?;
    assert_eq!(
        serde_json::to_value(response.result)?,
        json!({"published_at":expected["published_at"],"backups":[expected["backups"][0]]})
    );

    request = list_request()?;
    request.request_id = uuid::Uuid::now_v7().to_string();
    request.admin_operation_id.clone_from(&request.request_id);
    for (nonce, invalid) in [(46, None), (47, Some(b"{\"backups\":[{}]}".as_slice()))] {
        if let Some(invalid) = invalid {
            fs::write(directory.catalog(), invalid)?;
        } else {
            fs::remove_file(directory.catalog())?;
        }
        request.nonce = URL_SAFE_NO_PAD.encode([nonce; 16]);
        resign(&mut request)?;
        let response = agent.process(&request).await.map_err(code)?;
        let error = response.error.ok_or("missing unavailable refusal")?;
        assert_eq!(error.code, ErrorCode::AdmTargetUnavailable);
        assert!(error.retryable);
        assert!(response.result.is_none());
    }
    Ok(())
}

#[tokio::test]
async fn backup_list_reads_host_publication_of_completed_logical_archives() -> Result<(), WireError>
{
    use sha2::{Digest, Sha256};
    use std::process::Command;

    let directory = CatalogDirectory::new()?;
    let complete = directory.0.join("daily/20261105T100000Z");
    let partial = directory.0.join("daily/20261105T110000Z");
    fs::create_dir_all(&complete)?;
    fs::create_dir_all(&partial)?;
    let bytes = b"PGDMP inventory reader fixture";
    fs::write(complete.join("game.dump"), bytes)?;
    fs::write(partial.join("game.dump.partial"), bytes)?;

    let publisher = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../deploy/oracle/game-backup-inventory.py");
    let output = Command::new("python3")
        .arg(publisher)
        .arg("--spool")
        .arg(&directory.0)
        .arg("--catalog")
        .arg(directory.catalog())
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let mut agent = channel::agent()?;
    enable(&mut agent.config, &mut agent.policy, &directory.catalog())?;
    let response = agent.process(&list_request()?).await.map_err(code)?;
    let value = serde_json::to_value(response.result)?;
    let checksum: String = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        value["backups"],
        json!([{
            "backup_id":"20261105T100000Z",
            "created_at":"2026-11-05T10:00:00Z",
            "size_bytes":bytes.len().to_string(),
            "sha256":checksum,
            "restore_test":null
        }])
    );
    Ok(())
}
