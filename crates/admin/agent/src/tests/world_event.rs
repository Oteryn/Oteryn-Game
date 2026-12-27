use super::*;

const LIST: &str = "world.event.instance.list";
const DEFINITIONS: &str = "world.event.definition.list";
const CONTROL: &str = "world.event.control";

fn fixture() -> Result<serde_json::Value, WireError> {
    Ok(parse_json(include_bytes!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-11/world-event-control.v1.json"
    ))?)
}

/// The definitions follow the rule of the instances: a policy rule for a served World, and evidence
/// of the Game database.
#[tokio::test]
async fn event_definitions_are_offered_only_by_policy() -> Result<(), WireError> {
    let mut agent = agent()?;
    assert!(!agent.operations().contains(DEFINITIONS));
    let mut request = gpo_1_signed_request(&fixture()?, "list_request")?;
    request.operation = DEFINITIONS.into();
    resign(&mut request)?;
    agent.config.worlds = request.target.world_id.clone().into_iter().collect();
    agent.policy.operations.insert(
        DEFINITIONS.into(),
        crate::policy::OperationPolicy {
            min_risk_class: RiskClass::R1,
            allowed_permissions: [request.actor.permission.clone()].into(),
            worlds: request.target.world_id.clone().into_iter().collect(),
        },
    );
    assert!(agent.operations().contains(DEFINITIONS));
    assert_eq!(
        agent
            .process(&request)
            .await
            .map_err(|code| format!("{code:?}"))?
            .error
            .ok_or("no database")?
            .code,
        E::AdmTargetUnavailable
    );
    Ok(())
}

/// Neither operation is offered until the operator adds a policy rule. The command also needs
/// environment trust, as every effect with a canonical preview does.
#[tokio::test]
async fn event_operations_are_offered_only_by_policy() -> Result<(), WireError> {
    let mut agent = agent()?;
    let offered = |agent: &Agent<_, _, _>| {
        let operations = agent.operations();
        [LIST, CONTROL].map(|name| operations.contains(name))
    };
    assert_eq!(offered(&agent), [false, false]);

    let preview = gpo_1_signed_request(&fixture()?, "preview_request")?;
    let node = uuid::Uuid::now_v7();
    let path = std::env::temp_dir().join(format!("adm-gpo11-{node}.sock"));
    gpo_1_agent_route(&mut agent, &preview, &path, 1)?;
    assert_eq!(offered(&agent), [false, false]);

    let list = gpo_1_signed_request(&fixture()?, "list_request")?;
    agent.policy.operations.insert(
        LIST.into(),
        crate::policy::OperationPolicy {
            min_risk_class: RiskClass::R1,
            allowed_permissions: [list.actor.permission.clone()].into(),
            worlds: list.target.world_id.clone().into_iter().collect(),
        },
    );
    assert_eq!(offered(&agent), [true, false]);
    // The list is evidence of the Game database. Without one there is no empty page.
    assert_eq!(
        agent
            .process(&list)
            .await
            .map_err(|code| format!("{code:?}"))?
            .error
            .ok_or("no database")?
            .code,
        E::AdmTargetUnavailable
    );

    let result_key = ed25519_dalek::SigningKey::from_bytes(&[8; 32]);
    enable_environment_trust(&mut agent, "staging", &result_key, NOW - 60, NOW + 60)?;
    gpo_1_agent_route(&mut agent, &preview, &path, 1)?;
    assert!(agent.operations().contains(CONTROL));
    Ok(())
}
