//! Closed Phase 4 restore lifecycle wire bodies. Executors own live authority.
use crate::{EnforcementId, HostHash, HostId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A positive u64 represented exactly on the JSON wire.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(!try_from)]
#[serde(try_from = "String")]
pub struct RestoreNumber(#[schemars(schema_with = "restore_number_schema")] String);

fn restore_number_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    // JSON Schema has no numeric comparison for decimal strings. For a value
    // as long as the ceiling, allow the ceiling and each lower first digit
    // after an equal prefix. Shorter canonical values are all in range.
    let ceiling = u64::MAX.to_string();
    let mut branches = vec![
        format!("[1-9][0-9]{{0,{}}}", ceiling.len() - 2),
        ceiling.clone(),
    ];
    for (index, digit) in ceiling.bytes().enumerate().skip(1) {
        if digit > b'0' {
            let prefix = &ceiling[..index];
            let lower_digit = char::from(digit - 1);
            let suffix_len = ceiling.len() - index - 1;
            branches.push(format!("{prefix}[0-{lower_digit}][0-9]{{{suffix_len}}}"));
        }
    }
    schemars::json_schema!({
        "type": "string",
        "pattern": format!(r"^(?:{})(?![\s\S])", branches.join("|")),
        "minLength": 1,
        "maxLength": ceiling.len()
    })
}

impl TryFrom<String> for RestoreNumber {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.starts_with('0')
            || !value.bytes().all(|byte| byte.is_ascii_digit())
            || value.parse::<u64>().is_err()
        {
            return Err("expected canonical positive u64");
        }
        Ok(Self(value))
    }
}

/// Unpadded base64url SHA-256, including the canonical trailing sextet.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(!try_from)]
#[serde(try_from = "String")]
pub struct RestorePreviewDigest(
    #[schemars(regex(pattern = r"^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048](?![\s\S])"))] String,
);

impl TryFrom<String> for RestorePreviewDigest {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.len() != 43
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
            || !value
                .as_bytes()
                .last()
                .is_some_and(|byte| b"AEIMQUYcgkosw048".contains(byte))
        {
            return Err("expected canonical base64url SHA-256");
        }
        Ok(Self(value))
    }
}

closed!(ApplyMigrationsParams {
    database_id: HostId,
    maintenance_window_id: HostId,
    preview_digest: Option<RestorePreviewDigest>
});

closed!(ApplyMigrationsResult {
    migration_plan_digest: HostHash,
    applied_count: u32
});

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum DatabaseRestoreSource {
    Backup {
        backup_manifest_digest: HostHash,
    },
    PointInTime {
        backup_manifest_digest: HostHash,
        restore_point: RestoreNumber,
    },
}

closed!(DatabaseRestoreParams {
    database_id: HostId,
    maintenance_window_id: HostId,
    source: DatabaseRestoreSource,
    preview_digest: Option<RestorePreviewDigest>
});

closed!(DatabaseRestoreResult {
    restore_event_id: EnforcementId,
    new_recovery_generation: RestoreNumber
});

closed!(CharacterRestoreParams {
    snapshot_manifest_digest: HostHash,
    expected_character_revision: RestoreNumber,
    preview_digest: Option<RestorePreviewDigest>
});

closed!(CharacterRestoreResult {
    character_revision: RestoreNumber,
    reminted_items: u32,
    provenance_digest: HostHash
});
