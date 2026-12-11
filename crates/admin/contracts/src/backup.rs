use super::PageLimit;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

bounded_rows!(BackupRows, 100);

closed!(BackupListParams { limit: PageLimit });

closed!(BackupListResult {
    #[schemars(regex(pattern = "^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$"))]
    published_at: String,
    backups: BackupRows<BackupEntry>
});

impl BackupListResult {
    pub fn backups(&self) -> &[BackupEntry] {
        &self.backups.0
    }

    pub fn apply_limit(&mut self, params: BackupListParams) {
        self.backups.0.truncate(usize::from(params.limit.0));
    }
}

closed!(BackupEntry {
    #[schemars(regex(pattern = "^[0-9]{8}T[0-9]{6}Z$"))]
    backup_id: String,
    #[schemars(regex(pattern = "^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$"))]
    created_at: String,
    #[schemars(length(max = 20), regex(pattern = "^[1-9][0-9]*$"))]
    size_bytes: String,
    #[schemars(regex(pattern = "^[0-9a-f]{64}$"))]
    sha256: String,
    restore_test: BackupRestoreEvidence
});

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum BackupRestoreEvidence {
    Tested(BackupRestoreTest),
    NotTested(()),
}

closed!(BackupRestoreTest {
    status: BackupRestoreStatus,
    #[schemars(regex(pattern = "^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$"))]
    completed_at: String
});

wire_enum!(BackupRestoreStatus { Passed, Failed });
