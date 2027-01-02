use super::*;
#[test]
fn arena_completion_writes_all_five_canonical_goals() -> Result<(), String> {
    let lowered = super::super::loader::load_embedded_quest_state("arena-test")
        .map_err(|e| format!("{e:?}"))?;
    let catalogue = lowered.catalogue();
    let operation = catalogue
        .transition(COMPLETE)
        .ok_or("native arena binding")?;
    assert_eq!(operation, &transition()?);
    let changes = catalogue
        .evaluate(operation, &BTreeMap::new(), 0)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        changes
            .iter()
            .map(|change| change.after)
            .collect::<Vec<_>>(),
        [1, 10, 10, 10, 3]
    );
    assert!(catalogue.completes_after(operation, &changes));
    Ok(())
}
#[test]
fn arena_completion_rejects_renamed_or_stripped_completion_aliases() -> Result<(), String> {
    let operation = transition()?;
    super::super::admission_binding::validate(&operation, false)?;
    let mut alias = operation.clone();
    alias.key = "oteryn:quest-transition/arena-alias".into();
    alias.effects.clear();
    assert!(super::super::admission_binding::validate(&alias, false).is_err());
    Ok(())
}
