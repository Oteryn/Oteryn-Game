use super::*;

#[tokio::test]
async fn adm_g18_migrations_are_default_off_in_agent_process() -> Result<(), WireError> {
    let mut agent = agent()?;
    let mut command = request()?;
    command.operation = Operation::DbMigrationsApply.name().into();
    command.kind = Kind::Command;
    command.signature = sign(&command, &key())?;
    let result = agent
        .process(&command)
        .await
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        result.error.map(|error| error.code),
        Some(E::AdmUnknownOperation)
    );
    assert!(result.result.is_none());
    Ok(())
}
