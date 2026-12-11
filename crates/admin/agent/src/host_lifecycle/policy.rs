use oteryn_admin_contracts::{ErrorCode, HostAction, HostEnvironment};

/// The signed v1 test environment covers both test and staging installations.
pub(super) fn check(
    installed: HostEnvironment,
    requested: HostEnvironment,
    _action: &HostAction,
) -> Result<(), ErrorCode> {
    if installed == HostEnvironment::Production || installed != requested {
        return Err(ErrorCode::AdmForbidden);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_admin_contracts::WireError;
    use serde_json::json;

    #[test]
    fn production_policy_forbids_every_host_verb() -> Result<(), WireError> {
        let digest = "1".repeat(64);
        let verbs = [
            (
                "apply-nodespec",
                json!({"nodespec_digest":digest,"expected_revision":digest}),
            ),
            (
                "clear-reconciliation",
                json!({"reconciliation_id":"incident","evidence_digest":digest}),
            ),
            (
                "deploy",
                json!({"release":{"image_digest":digest,"git_sha":"2".repeat(40),
                "package_digest":digest,"rules_abi":"v1","migration_scope":"none","rollback_safe":false,
                "signer_key_id":"release","signature":"A".repeat(86)},"mode":"forward","drain_receipt":digest}),
            ),
            (
                "install-cert",
                json!({"certificate_digest":digest,"spki_digest":digest}),
            ),
            (
                "provision-node",
                json!({"profile_id":"node","nodespec_digest":digest}),
            ),
            ("restart", json!({"drain_receipt":digest})),
            ("start", json!({})),
            ("status", json!({})),
            ("stop", json!({"drain_receipt":digest})),
        ];
        for (verb, arguments) in verbs {
            let action = serde_json::from_value(json!({"verb":verb,"arguments":arguments}))?;
            for environment in [HostEnvironment::Production, HostEnvironment::Test] {
                assert_eq!(
                    check(HostEnvironment::Production, environment, &action),
                    Err(ErrorCode::AdmForbidden),
                    "{verb}"
                );
            }
            assert_eq!(
                check(HostEnvironment::Test, HostEnvironment::Production, &action),
                Err(ErrorCode::AdmForbidden),
                "{verb}"
            );
            assert_eq!(
                check(HostEnvironment::Test, HostEnvironment::Test, &action),
                Ok(())
            );
        }
        Ok(())
    }
}
