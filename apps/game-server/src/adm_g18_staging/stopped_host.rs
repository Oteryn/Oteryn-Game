use super::sha256_hex;
use ed25519_dalek::VerifyingKey;
use oteryn_admin_contracts::{
    HostAction, HostEnvelope, HostHash, HostId, HostNumber, HostReceipt, HostReceiptStatus,
    HostSafePoint, HostState, canonical, signed_bytes, verify_signature,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostStopFenceError {
    Binding,
    ReceiptKey,
    NotStopped,
}

/// The host owner must supply the current stopped sequence while it holds
/// the fence against start, restart and deploy. A historical receipt alone
/// cannot guard a cutover.
pub struct StoppedHost<'a> {
    pub stop: &'a HostEnvelope,
    pub current_sequence: HostNumber,
    pub receipt_key_id: &'a HostId,
    pub receipt_key: &'a VerifyingKey,
}

/// Verify an ADM-03 terminal receipt against a locally pinned active stop.
pub fn verify_stopped_host(
    expected: &StoppedHost<'_>,
    receipt: &HostReceipt,
) -> Result<HostHash, HostStopFenceError> {
    let signature =
        serde_json::to_value(&receipt.signature).map_err(|_| HostStopFenceError::ReceiptKey)?;
    if receipt.signer_key_id != *expected.receipt_key_id
        || expected.receipt_key.is_weak()
        || signature.as_str().is_none_or(|signature| {
            verify_signature(receipt, signature, expected.receipt_key).is_err()
        })
    {
        return Err(HostStopFenceError::ReceiptKey);
    }
    let stop = expected.stop;
    let request_digest = signed_bytes(stop).map_err(|_| HostStopFenceError::Binding)?;
    let request_digest =
        HostHash::try_from(sha256_hex(&request_digest)).map_err(|_| HostStopFenceError::Binding)?;
    if stop.dry_run
        || !matches!(&stop.action, HostAction::Stop(_))
        || receipt.command_id != stop.command_id
        || receipt.host_id != stop.host_id
        || receipt.node_id != stop.node_id
        || receipt.seq != stop.seq
        || receipt.seq != expected.current_sequence
        || receipt.request_digest != request_digest
    {
        return Err(HostStopFenceError::Binding);
    }
    if receipt.status != HostReceiptStatus::Succeeded
        || receipt.state != HostState::Stopped
        || receipt.safe_point != HostSafePoint::AfterSave
        || receipt.impact.is_some()
        || receipt.error.is_some()
    {
        return Err(HostStopFenceError::NotStopped);
    }
    let receipt = canonical(receipt).map_err(|_| HostStopFenceError::Binding)?;
    HostHash::try_from(sha256_hex(&receipt)).map_err(|_| HostStopFenceError::Binding)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;
    use oteryn_admin_contracts::{HOST_CONTRACT, WireError, sign};
    use serde_json::json;

    #[test]
    fn adm_g18_staging_requires_current_signed_host_stop_and_save() -> Result<(), WireError> {
        let fixture = oteryn_admin_contracts::parse_json(include_bytes!(
            "../../../../docs/contracts/admin-host-lifecycle/v1/vectors/stop-valid.json"
        ))?;
        let stop: HostEnvelope = serde_json::from_value(fixture["envelope"].clone())?;
        let signing = SigningKey::from_bytes(&[52; 32]);
        let verification = signing.verifying_key();
        let key_id = HostId::try_from("maintenance-host".to_owned())?;
        let digest = sha256_hex(&signed_bytes(&stop)?);
        let mut wire = json!({
            "contract": HOST_CONTRACT, "command_id": stop.command_id,
            "host_id": stop.host_id, "node_id": stop.node_id, "seq": stop.seq,
            "request_digest": digest, "status": "succeeded", "state": "stopped",
            "safe_point": "after-save", "error": null, "audit_id": "saved-maintenance",
            "impact": null, "recorded_at": 1700000001, "signer_key_id": key_id,
            "signature": "",
        });
        wire["signature"] = json!(sign(&wire, &signing)?);
        let receipt: HostReceipt = serde_json::from_value(wire.clone())?;
        let current = StoppedHost {
            stop: &stop,
            current_sequence: stop.seq,
            receipt_key_id: &key_id,
            receipt_key: &verification,
        };
        assert_eq!(
            verify_stopped_host(&current, &receipt),
            Ok(HostHash::try_from(sha256_hex(&canonical(&receipt)?))?),
        );
        let advanced = StoppedHost {
            current_sequence: HostNumber::try_from(9)?,
            ..current
        };
        assert_eq!(
            verify_stopped_host(&advanced, &receipt),
            Err(HostStopFenceError::Binding),
        );

        wire["safe_point"] = json!("after-drain");
        let tampered = serde_json::from_value(wire.clone())?;
        assert_eq!(
            verify_stopped_host(&current, &tampered),
            Err(HostStopFenceError::ReceiptKey),
        );
        wire["signature"] = json!(sign(&wire, &signing)?);
        let drained = serde_json::from_value(wire)?;
        assert_eq!(
            verify_stopped_host(&current, &drained),
            Err(HostStopFenceError::NotStopped),
        );
        Ok(())
    }
}
