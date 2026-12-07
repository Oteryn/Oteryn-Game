use crate::{Request, WireError, digest};

/// Canonical Game effect intent shared by preview and execution. Delivery,
/// approval and execution-only preview data are outside the intent.
pub fn effect_intent_digest(request: &Request) -> Result<String, WireError> {
    let mut params = request.params.clone();
    params
        .as_object_mut()
        .ok_or("ADM params must be an object")?
        .remove("preview_digest");
    digest(&(
        "oteryn.adm-effect-intent.v1",
        &request.operation,
        request.operation_version,
        &request.actor.admin_id,
        &request.actor.permission,
        &request.reason,
        request.risk_class,
        &request.target,
        params,
    ))
}

/// The command additionally fixes preview versus execution and the expected
/// approval preview. Fresh delivery credentials cannot change either.
pub fn effect_command_digest(request: &Request) -> Result<String, WireError> {
    digest(&(
        "oteryn.adm-effect-command.v1",
        effect_intent_digest(request)?,
        request.dry_run,
        request.params.get("preview_digest"),
    ))
}
