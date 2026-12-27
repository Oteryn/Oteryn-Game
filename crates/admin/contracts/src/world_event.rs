//! GPO-11 event controls: the instance list and the World event command.
use crate::EnforcementId;
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, de::Error};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EventAction {
    Start,
    Stop,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EventState {
    Scheduled,
    Running,
    Cancelled,
    NotStarted,
}

/// What a transition does to rewards or to spawned assets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum EventImpact {
    None,
    Definition,
}

/// Unix milliseconds as canonical decimal strings.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventScheduleWindow {
    #[serde(deserialize_with = "positive")]
    #[schemars(regex(pattern = "^[1-9][0-9]{0,19}$"))]
    pub starts_at_ms: String,
    #[serde(deserialize_with = "positive")]
    #[schemars(regex(pattern = "^[1-9][0-9]{0,19}$"))]
    pub ends_at_ms: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventControlParams {
    pub action: EventAction,
    pub event_instance_id: EnforcementId,
    #[serde(deserialize_with = "definition")]
    #[schemars(length(min = 1, max = 128))]
    pub event_definition_id: String,
    #[serde(deserialize_with = "revision")]
    #[schemars(regex(pattern = "^[0-9a-f]{64}$"))]
    pub definition_revision: String,
    #[serde(deserialize_with = "positive")]
    #[schemars(regex(pattern = "^[1-9][0-9]{0,19}$"))]
    pub expected_state_revision: String,
    pub schedule_window: EventScheduleWindow,
    /// Reserved for a transition on one Channel. Every transition covers the whole World and refuses it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<EnforcementId>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::market_moderation::decode_preview_digest"
    )]
    #[schemars(regex(pattern = "^[A-Za-z0-9_-]{42}[AEIMQUYcgkosw048]$"))]
    pub preview_digest: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventChannelTarget {
    pub channel_id: EnforcementId,
    pub owner_generation: String,
}

/// The Game's frozen transition. It is the plan of the database owner, member for member.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventPlan {
    pub action: EventAction,
    pub risk_class: crate::RiskClass,
    pub world_id: EnforcementId,
    pub event_instance_id: EnforcementId,
    pub event_definition_id: String,
    pub definition_revision: String,
    pub state_revision: String,
    pub reset_epoch: String,
    pub schedule_window: EventScheduleWindow,
    #[schemars(length(min = 1, max = 12))]
    pub targets: Vec<EventChannelTarget>,
    pub old_state: EventState,
    pub new_state: EventState,
    pub reward_impact: EventImpact,
    pub cleanup_impact: EventImpact,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EventControlResult {
    Preview {
        plan: Box<EventPlan>,
    },
    Transitioned {
        world_id: EnforcementId,
        event_instance_id: EnforcementId,
        event_definition_id: String,
        definition_revision: String,
        old_state: EventState,
        new_state: EventState,
        state_revision: String,
        transitioned_at_ms: String,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventInstance {
    pub event_instance_id: EnforcementId,
    pub event_definition_id: String,
    pub definition_revision: String,
    /// SCHEDULED or RUNNING. An ended or cancelled instance is not listed.
    pub state: EventState,
    pub schedule_window: EventScheduleWindow,
    pub state_revision: String,
    pub reset_epoch: String,
    pub channel_ids: Vec<EnforcementId>,
    /// Whether a CANCEL would have been accepted at `observed_at_ms`.
    pub cancellable: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventInstancePage {
    pub world_id: EnforcementId,
    pub observed_at_ms: String,
    #[schemars(length(max = 100))]
    pub instances: Vec<EventInstance>,
    pub next_cursor: Option<EnforcementId>,
}

/// One raid that has a schedule in the active reset of the World.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventDefinition {
    pub event_definition_id: String,
    pub definition_revision: String,
    pub state_revision: String,
    pub reset_epoch: String,
    /// Whether the scheduler would have taken a START at `observed_at_ms`. The node also checks its
    /// own allowlist, the catalogue and the pause between raids.
    pub startable: bool,
    /// The reserved or running instance of this definition.
    pub active_instance_id: Option<EnforcementId>,
    pub last_started_at_ms: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventDefinitionPage {
    pub world_id: EnforcementId,
    pub observed_at_ms: String,
    #[schemars(length(max = 100))]
    pub definitions: Vec<EventDefinition>,
    pub next_cursor: Option<String>,
}

fn checked<'de, D: Deserializer<'de>>(
    deserializer: D,
    valid: impl FnOnce(&str) -> bool,
    expected: &str,
) -> Result<String, D::Error> {
    let value = String::deserialize(deserializer)?;
    if valid(&value) {
        Ok(value)
    } else {
        Err(D::Error::custom(expected))
    }
}

fn positive<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    checked(
        deserializer,
        |s| s.parse::<u64>().is_ok_and(|n| n > 0 && n.to_string() == s),
        "expected a positive canonical decimal string",
    )
}

fn revision<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    checked(
        deserializer,
        |s| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        },
        "expected a lowercase hexadecimal SHA-256 digest",
    )
}

fn definition<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    checked(
        deserializer,
        |s| (1..=128).contains(&s.len()),
        "expected 1 to 128 bytes",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        EffectPreview, NodeCommand, Operation, PreviewImpact, Request, Response, WireError,
    };
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use ed25519_dalek::SigningKey;
    use serde_json::{Value, json};
    use std::path::Path;

    const WORLD: &str = "2a020304-0506-7008-800a-0b0c0d0e0f2a";
    const INSTANCE: &str = "35020304-0506-7008-800a-0b0c0d0e0f35";
    const CHANNEL: &str = "2b020304-0506-7008-800a-0b0c0d0e0f2b";

    fn signed<T: Serialize>(value: &T, key: &SigningKey) -> Result<Value, WireError> {
        let mut json = serde_json::to_value(value)?;
        json["signature"] = json!(crate::sign(value, key)?);
        Ok(json)
    }

    /// The whole operator flow: list, preview, approved cancellation, signed with a test key.
    fn flow() -> Result<Value, WireError> {
        let key = SigningKey::from_bytes(&[11; 32]);
        let target =
            json!({"world_id": WORLD, "node_id": null, "character_id": null, "account_ref": null});
        let window = json!({"starts_at_ms": "4070908860000", "ends_at_ms": "4070909460000"});
        let params = json!({
            "action": "CANCEL", "event_instance_id": INSTANCE,
            "event_definition_id": "raid:abdendriel.bearsandwasps",
            "definition_revision": "07".repeat(32), "expected_state_revision": "1",
            "schedule_window": window,
        });
        let request = |operation: &str, kind, risk, permission, params, id: u8| {
            json!({
                "contract": crate::CONTRACT, "operation": operation, "operation_version": 1,
                "kind": kind, "target": target,
                "request_id": format!("0197b300-8000-7000-8000-0000000011{id:02x}"),
                "admin_operation_id": format!("0197b300-8000-7000-8000-0000000012{id:02x}"),
                "params": params, "dry_run": false,
                "actor": {
                    "admin_id": "gpo-event-requester", "roles": ["senior_gm"], "permission": permission,
                    "mfa_at": "2099-01-01T00:00:05Z", "step_up_at": "2099-01-01T00:00:05Z",
                    "ip_hash": "fixture-operator", "session_ref": "fixture-session"
                },
                "reason": {"code": "EVENT_CONTROL", "text": "Cancel the reserved raid", "ticket_ref": "GPO-11"},
                "approvals": [], "risk_class": risk,
                "issued_at": "2099-01-01T00:00:05Z", "expires_at": "2099-01-01T00:05:05Z",
                "nonce": "KSkpKSkpKSkpKSkpKSkpKQ", "signer_key_id": "gpo-11-fixture-key",
                "signature": ""
            })
        };
        let typed = |value: Value| -> Result<Request, WireError> {
            let request: Request = serde_json::from_value(value)?;
            Ok(serde_json::from_value(signed(&request, &key)?)?)
        };
        let mut list = request(
            "world.event.instance.list",
            "query",
            "R1",
            "game.world.event.read",
            json!({"limit": 50, "cursor": null}),
            1,
        );
        // A query has one identity.
        list["admin_operation_id"] = list["request_id"].clone();
        let list = typed(list)?;
        let control = |id| {
            request(
                "world.event.control",
                "command",
                "R4",
                "game.world.event.control",
                params.clone(),
                id,
            )
        };
        let mut preview = control(2);
        preview["dry_run"] = json!(true);
        let preview = typed(preview)?;
        let plan: EventPlan = serde_json::from_value(json!({
            "action": "CANCEL", "risk_class": "R4", "world_id": WORLD,
            "event_instance_id": INSTANCE, "event_definition_id": params["event_definition_id"],
            "definition_revision": params["definition_revision"], "state_revision": "1",
            "reset_epoch": "1", "schedule_window": window,
            "targets": [{"channel_id": CHANNEL, "owner_generation": "1"}],
            "old_state": "SCHEDULED", "new_state": "CANCELLED",
            "reward_impact": "NONE", "cleanup_impact": "NONE"
        }))?;
        let artifact =
            EffectPreview::new(&preview, PreviewImpact::WorldEvent { plan: plan.clone() })?;
        let mut execution = control(3);
        execution["params"]["preview_digest"] = json!(artifact.digest()?);
        execution["issued_at"] = json!("2099-01-01T00:00:12Z");
        execution["approvals"] = json!([{
            "admin_id": "gpo-event-approver", "approved_at": "2099-01-01T00:00:10Z",
            "approval_id": "gpo-11-fixture-approval"
        }]);
        let execution = typed(execution)?;
        artifact
            .require_match(&execution)
            .map_err(|code| format!("{code:?}"))?;

        let response = |request: &Request, result, preview| -> Result<Value, WireError> {
            let response: Response = serde_json::from_value(json!({
                "request_id": request.request_id, "admin_operation_id": request.admin_operation_id,
                "status": "succeeded", "error": null, "result": result,
                "dry_run_preview": preview, "game_ledger_id": null, "audit_event_ids": [],
                "effective_revision": null, "progress": null,
                "completed_at": "2099-01-01T00:00:13Z", "agent_id": "gpo-11-fixture-agent",
                "agent_build": "fixture-build", "signature": ""
            }))?;
            signed(&response, &key)
        };
        let listed = response(
            &list,
            json!({
                "world_id": WORLD, "observed_at_ms": "4070908805000", "next_cursor": null,
                "instances": [{
                    "event_instance_id": INSTANCE,
                    "event_definition_id": params["event_definition_id"],
                    "definition_revision": params["definition_revision"], "state": "SCHEDULED",
                    "schedule_window": window, "state_revision": "1", "reset_epoch": "1",
                    "channel_ids": [CHANNEL], "cancellable": true
                }]
            }),
            Value::Null,
        )?;
        let previewed = response(
            &preview,
            json!({"kind": "preview", "plan": plan}),
            json!({
                "digest": artifact.digest()?,
                "effects": [
                    {"aggregate": "event_instance", "id": INSTANCE, "before_revision": "1", "after_revision": "2"},
                    {"aggregate": "event_channel", "id": CHANNEL, "before_revision": "1", "after_revision": "1"}
                ]
            }),
        )?;
        let cancelled = response(
            &execution,
            json!({
                "kind": "transitioned", "world_id": WORLD, "event_instance_id": INSTANCE,
                "event_definition_id": params["event_definition_id"],
                "definition_revision": params["definition_revision"],
                "old_state": "SCHEDULED", "new_state": "CANCELLED", "state_revision": "2",
                "transitioned_at_ms": "4070908813000"
            }),
            Value::Null,
        )?;
        Ok(json!({
            "public_key": URL_SAFE_NO_PAD.encode(key.verifying_key().as_bytes()), "list_request": list, "list_response": listed,
            "preview_request": preview, "preview_artifact": artifact,
            "preview_response": previewed, "execution_request": execution,
            "execution_response": cancelled
        }))
    }

    #[test]
    fn gpo_11_event_control_signed_fixture_covers_the_operator_flow() -> Result<(), WireError> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../../../docs/contracts/admin-control/v1/fixtures/gpo-11/world-event-control.v1.json",
        );
        let text = serde_json::to_string_pretty(&flow()?)? + "\n";
        if std::env::var_os("UPDATE_ADMIN_GOLDENS").is_some() {
            std::fs::write(&path, &text)?;
        }
        assert_eq!(std::fs::read_to_string(&path)?, text);

        let fixture: Value = serde_json::from_str(&text)?;
        let key = SigningKey::from_bytes(&[11; 32]).verifying_key();
        for (request, response) in [
            ("list_request", "list_response"),
            ("preview_request", "preview_response"),
            ("execution_request", "execution_response"),
        ] {
            let request: Request = serde_json::from_value(fixture[request].clone())?;
            crate::verify_signature(&request, &request.signature, &key)?;
            let op = Operation::parse(&request.operation).ok_or("operation missing")?;
            op.validate_target(&request.target)?;
            op.validate_params(&request.params)?;
            assert_eq!(request.actor.permission, op.permission());
            if op == Operation::WorldEventControl {
                assert!(matches!(
                    NodeCommand::decode(&request).map_err(|code| format!("{code:?}"))?,
                    NodeCommand::WorldEventControl(_)
                ));
            }
            op.validate_result(&fixture[response]["result"])?;
            let response: Response = serde_json::from_value(fixture[response].clone())?;
            crate::verify_signature(&response, &response.signature, &key)?;
        }
        Ok(())
    }

    #[test]
    fn gpo_11_event_control_params_and_target_are_closed() -> Result<(), WireError> {
        let fixture = flow()?;
        let op = Operation::WorldEventControl;
        let params = &fixture["preview_request"]["params"];
        op.validate_params(params)?;
        for (member, value) in [
            ("action", json!("PAUSE")),
            ("definition_revision", json!("07".repeat(31))),
            ("definition_revision", json!("AB".repeat(32))),
            ("event_definition_id", json!("")),
            ("event_definition_id", json!("a".repeat(129))),
            ("event_instance_id", json!("0")),
            ("expected_state_revision", json!("0")),
            ("expected_state_revision", json!("01")),
            ("expected_state_revision", json!(1)),
            ("schedule_window", json!({"starts_at_ms": "1"})),
            ("other", json!(1)),
        ] {
            let mut changed = params.clone();
            changed[member] = value;
            assert!(op.validate_params(&changed).is_err(), "{member}");
        }
        for op in [
            op,
            Operation::WorldEventDefinitionList,
            Operation::WorldEventInstanceList,
        ] {
            for (member, value) in [
                ("world_id", Value::Null),
                ("node_id", json!(WORLD)),
                ("character_id", json!(WORLD)),
                ("account_ref", json!(WORLD)),
            ] {
                let mut target = fixture["preview_request"]["target"].clone();
                target[member] = value;
                assert!(
                    op.validate_target(&serde_json::from_value(target)?)
                        .is_err(),
                    "{member}"
                );
            }
        }
        Ok(())
    }
}
