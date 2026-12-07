#[test]
fn gpo_1_impact_is_installed_by_the_production_migrator() {
    assert!(
        oteryn_gameplay_durability::GAME_MIGRATOR
            .iter()
            .any(|migration| migration.version == 3637
                && migration.description == "world maintenance impact"
                && migration
                    .sql
                    .as_str()
                    .contains("CREATE FUNCTION public.game_maintenance_channel_impact_v1(")),
        "the Game migrator must install the versioned maintenance impact owner"
    );
}
