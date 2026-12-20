use super::fixture::clone_database_name;

#[test]
fn test_database_names_stay_unique_within_postgres_identifier_limit() {
    let tag = "quest_catalogue_chests_every_supported_source_placement_use_replay_and_refusal";
    let names: Vec<_> = (0..1024)
        .map(|ordinal| clone_database_name(tag, &format!("{ordinal:032x}")))
        .collect();
    let postgres_names: std::collections::BTreeSet<_> = names
        .iter()
        .map(|name| &name[..name.len().min(63)])
        .collect();
    assert_eq!(postgres_names.len(), names.len());
    assert!(names.iter().all(|name| name.len() <= 63));
}
