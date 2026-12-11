use crate::{EnforcementId, Request, SessionGeneration, UnixMillis};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Placement shape is closed independently of the native Character Service v2.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "command", deny_unknown_fields)]
pub enum PlacementMove {
    TransferCharacterChannel {
        world_id: EnforcementId,
        expected_from_channel_id: EnforcementId,
        target_channel_id: EnforcementId,
    },
    TransferCharacterWorld {
        expected_from_world_id: EnforcementId,
        target_world_id: EnforcementId,
    },
}

impl PlacementMove {
    pub fn source(&self) -> (&str, Option<&str>) {
        match self {
            Self::TransferCharacterChannel {
                world_id,
                expected_from_channel_id,
                ..
            } => (world_id.as_str(), Some(expected_from_channel_id.as_str())),
            Self::TransferCharacterWorld {
                expected_from_world_id,
                ..
            } => (expected_from_world_id.as_str(), None),
        }
    }

    pub fn destination(&self) -> (&str, Option<&str>) {
        match self {
            Self::TransferCharacterChannel {
                world_id,
                target_channel_id,
                ..
            } => (world_id.as_str(), Some(target_channel_id.as_str())),
            Self::TransferCharacterWorld {
                target_world_id, ..
            } => (target_world_id.as_str(), None),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "profile", rename_all = "snake_case", deny_unknown_fields)]
pub enum PlacementAuthorization {
    OwnerConsent {
        consent_ref: EnforcementId,
        owner_authenticated_at_ms: UnixMillis,
        consented_at_ms: UnixMillis,
        consent_expires_at_ms: UnixMillis,
    },
    StaffRepair {
        repair_decision_ref: EnforcementId,
    },
}

impl PlacementAuthorization {
    pub fn profile(&self) -> &'static str {
        match self {
            Self::OwnerConsent { .. } => "owner_consent",
            Self::StaffRepair { .. } => "staff_repair",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlacementParams {
    pub account_id: EnforcementId,
    pub character_id: EnforcementId,
    pub transfer_operation_id: EnforcementId,
    pub expected_character_revision: SessionGeneration,
    pub expected_lifecycle_revision: SessionGeneration,
    pub capacity_reservation_ref: EnforcementId,
    pub transfer_policy_revision: SessionGeneration,
    pub authorization: PlacementAuthorization,
    pub placement: PlacementMove,
    pub preview_digest: Option<String>,
}

impl PlacementParams {
    pub fn matches_request(&self, request: &Request) -> bool {
        let source = self.placement.source();
        request.target.account_ref.as_deref() == Some(self.account_id.as_str())
            && request.target.character_id.as_deref() == Some(self.character_id.as_str())
            && request.target.world_id.as_deref() == Some(source.0)
            && source != self.placement.destination()
            && if request.dry_run {
                request.admin_operation_id != self.transfer_operation_id.as_str()
                    && self.preview_digest.is_none()
            } else {
                request.admin_operation_id == self.transfer_operation_id.as_str()
                    && self.preview_digest.as_ref().is_some_and(|digest| {
                        digest.len() == 43
                            && digest
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                    })
            }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "command", deny_unknown_fields)]
pub enum PlacementOutcome {
    TransferCharacterChannel {
        world_id: String,
        from_channel_id: String,
        channel_id: String,
    },
    TransferCharacterWorld {
        from_world_id: String,
        world_id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlacementResult {
    pub account_id: String,
    pub character_id: String,
    pub character_revision: String,
    pub projection_epoch: String,
    pub projection_revision: String,
    pub recovery_generation: String,
    pub placement: PlacementOutcome,
}

impl PlacementAuthorization {
    pub fn owner_window(&self) -> Option<(u64, u64, u64)> {
        match self {
            Self::OwnerConsent {
                owner_authenticated_at_ms,
                consented_at_ms,
                consent_expires_at_ms,
                ..
            } => Some((
                owner_authenticated_at_ms.value(),
                consented_at_ms.value(),
                consent_expires_at_ms.value(),
            )),
            Self::StaffRepair { .. } => None,
        }
    }
}

/// Current-generation evidence for the original paid placement delivery.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlacementSettlementEvidence {
    pub contract: String,
    pub issuer: String,
    pub admin_operation_id: String,
    pub request_id: String,
    pub intent_digest: String,
    pub current_agent_id: String,
    pub current_owner_epoch: u64,
    pub recovery_generation: SessionGeneration,
    pub recovery_event_id: EnforcementId,
    pub outcome: PlacementSettlementOutcome,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "status",
    content = "receipt",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum PlacementSettlementOutcome {
    Committed(Box<crate::NodeReceipt>),
    NoEffect(crate::NoEffectReceipt),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedPlacementSettlement {
    pub evidence: PlacementSettlementEvidence,
    pub signature: String,
}

impl SignedPlacementSettlement {
    pub fn issue(
        evidence: PlacementSettlementEvidence,
        key: &ed25519_dalek::SigningKey,
    ) -> Result<Self, crate::WireError> {
        let mut signed = Self {
            evidence,
            signature: String::new(),
        };
        signed.validate()?;
        signed.signature = crate::sign(&signed, key)?;
        Ok(signed)
    }

    pub fn verify(&self, key: &ed25519_dalek::VerifyingKey) -> Result<(), crate::WireError> {
        self.validate()?;
        crate::verify_signature(self, &self.signature, key)
    }

    fn validate(&self) -> Result<(), crate::WireError> {
        let evidence = &self.evidence;
        if evidence.contract != "oteryn.character-placement-settlement.v1"
            || evidence.current_owner_epoch == 0
        {
            return Err("invalid placement settlement identity".into());
        }
        if let PlacementSettlementOutcome::Committed(receipt) = &evidence.outcome
            && (receipt.request_id != evidence.request_id
                || receipt.operation_id != evidence.admin_operation_id
                || receipt.preview.is_some()
                || receipt.result.operation() != crate::Operation::CharacterTransferPlacement)
        {
            return Err("settlement receipt does not match its placement".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        EffectLedgerEvidence, EffectPreview, NodeCommand, Operation, Response, Status, WireError,
        verify_signature,
    };
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use ed25519_dalek::VerifyingKey;
    use serde_json::{Value, json};
    use std::{fs, path::PathBuf};

    fn contract_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../docs/contracts/admin-control/v1")
    }

    fn fixture(stem: &str) -> Result<Value, WireError> {
        let file = contract_dir()
            .join("fixtures/gpo-14-b")
            .join(format!("{stem}.json"));
        Ok(crate::parse_json(&fs::read(file)?)?)
    }

    fn key(name: &str) -> Result<VerifyingKey, WireError> {
        let keys = fixture("placement-fixture-keys")?;
        let bytes = URL_SAFE_NO_PAD.decode(keys[name].as_str().ok_or("missing fixture key")?)?;
        Ok(VerifyingKey::from_bytes(
            &bytes.try_into().map_err(|_| "invalid key size")?,
        )?)
    }

    #[test]
    fn placement_v1_is_decoded_by_the_production_node_owner() -> Result<(), WireError> {
        let request: Request = serde_json::from_value(fixture("placement-channel-owner-request")?)?;
        assert!(
            NodeCommand::decode(&request).is_ok(),
            "{:?}",
            NodeCommand::decode(&request)
        );
        Ok(())
    }

    #[test]
    fn placement_routes_closed_profiles_and_binds_the_exact_preview() -> Result<(), WireError> {
        let op = Operation::parse("character.transfer.placement")
            .ok_or("placement is not registered")?;
        assert_eq!(op.minimum(), crate::RiskClass::R4);
        assert!(crate::OFFLINE_CHARACTER_OPERATIONS.contains(&op));
        for stem in ["placement-channel-owner", "placement-world-staff"] {
            let execution: Request = serde_json::from_value(fixture(&format!("{stem}-request"))?)?;
            let dry_run: Request =
                serde_json::from_value(fixture(&format!("{stem}-preview-request"))?)?;
            let preview: EffectPreview =
                serde_json::from_value(fixture(&format!("{stem}-preview-artifact"))?)?;
            for request in [&execution, &dry_run] {
                verify_signature(request, &request.signature, &key("request_public_key")?)?;
                let NodeCommand::CharacterTransferPlacement(params) =
                    NodeCommand::decode(request).map_err(|error| format!("{error:?}"))?
                else {
                    return Err("request did not route to the placement owner".into());
                };
                assert!(params.matches_request(request));
            }
            assert_eq!(preview.require_match(&execution), Ok(()));
            let mut stale = execution.clone();
            stale.params["expected_character_revision"] = json!("5");
            assert_eq!(
                preview.require_match(&stale),
                Err(crate::ErrorCode::AdmPreviewStale)
            );
            let mut bad_input = execution;
            bad_input.params["placement"]["private_price"] = json!(1);
            assert!(matches!(
                NodeCommand::decode(&bad_input),
                Err(crate::ErrorCode::AdmInvalidParams)
            ));
        }
        Ok(())
    }

    #[test]
    fn placement_result_and_refusal_fixtures_match_closed_wire() -> Result<(), WireError> {
        let op = Operation::CharacterTransferPlacement;
        let key = key("result_public_key")?;
        for stem in ["placement-channel-owner", "placement-world-staff"] {
            let value = fixture(&format!("{stem}-committed"))?;
            let signed: Response = serde_json::from_value(value.clone())?;
            verify_signature(&signed, &signed.signature, &key)?;
            assert!(matches!(signed.status, Status::Succeeded));
            op.validate_result(&value["result"])?;
            let mut bad_result = value["result"].clone();
            bad_result["duplicate_placement"] = json!(true);
            assert!(op.validate_result(&bad_result).is_err());
            let preview: Response =
                serde_json::from_value(fixture(&format!("{stem}-preview-result"))?)?;
            verify_signature(&preview, &preview.signature, &key)?;
            assert!(preview.result.is_none() && preview.dry_run_preview.is_some());
        }
        for entry in fs::read_dir(contract_dir().join("fixtures/gpo-14-b"))? {
            let path = entry?.path();
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("placement-refusal-"))
            {
                let response: Response = serde_json::from_slice(&fs::read(path)?)?;
                verify_signature(&response, &response.signature, &key)?;
                assert!(matches!(
                    response.status,
                    Status::Rejected | Status::Expired
                ));
                let error = response.error.ok_or("missing refusal")?;
                assert_eq!(error.retryable, error.code.retryable());
            }
        }
        for state in ["committed", "no-effect", "issued-unknown"] {
            let _: EffectLedgerEvidence =
                serde_json::from_value(fixture(&format!("placement-ledger-{state}"))?)?;
        }
        Ok(())
    }

    #[test]
    fn placement_settlement_is_signed_and_preserves_the_original_receipt() -> Result<(), WireError>
    {
        let result_key = key("result_public_key")?;
        for stem in ["committed", "no-effect"] {
            let proof: SignedPlacementSettlement =
                serde_json::from_value(fixture(&format!("placement-settlement-{stem}"))?)?;
            proof.verify(&result_key)?;
            let outcome = serde_json::to_value(&proof.evidence.outcome)?;
            let original = fixture(&format!("placement-ledger-{stem}"))?;
            assert_eq!(outcome["receipt"], original["receipt"]);
            assert_eq!(proof.evidence.recovery_generation.as_str(), "8");
            assert_eq!(
                proof.evidence.admin_operation_id,
                original["admin_operation_id"]
            );
        }
        Ok(())
    }

    #[test]
    fn placement_schemas_match_exported_catalog() -> Result<(), WireError> {
        for (name, schema) in crate::schemas()? {
            let path = contract_dir().join(name);
            if std::env::var_os("UPDATE_ADMIN_GOLDENS").is_some() {
                fs::write(&path, &schema)?;
            }
            assert_eq!(fs::read_to_string(path)?, schema);
        }
        Ok(())
    }
}
