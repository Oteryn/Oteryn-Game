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

#[test]
fn gpo_1_maintenance_windows_are_installed_by_the_production_migrator() -> Result<(), &'static str>
{
    let migration = oteryn_gameplay_durability::GAME_MIGRATOR
        .iter()
        .find(|migration| migration.version == 3637)
        .ok_or("the Game migrator must embed migration 3637")?;
    for entry_point in [
        "game_register_maintenance_window_v1",
        "game_cancel_maintenance_window_v1",
        "game_read_maintenance_window_v1",
        "game_lock_maintenance_window_v1",
    ] {
        let function = format!("CREATE FUNCTION public.{entry_point}(");
        assert!(migration.sql.as_str().contains(&function), "{entry_point}");
    }
    Ok(())
}

#[test]
fn gpo_1_maintenance_scope_reader_is_installed_by_the_production_migrator()
-> Result<(), &'static str> {
    let migration = oteryn_gameplay_durability::GAME_MIGRATOR
        .iter()
        .find(|migration| migration.version == 3637)
        .ok_or("the Game migrator must embed migration 3637")?;
    assert!(
        migration
            .sql
            .as_str()
            .contains("CREATE FUNCTION public.game_maintenance_scope_impact_v1(")
    );
    Ok(())
}

#[test]
fn gpo_1_job_reader_and_drain_fence_are_installed_by_the_production_migrator()
-> Result<(), &'static str> {
    let migration = oteryn_gameplay_durability::GAME_MIGRATOR
        .iter()
        .find(|migration| migration.version == 3637)
        .ok_or("the Game migrator must embed migration 3637")?;
    for entry_point in [
        "game_read_maintenance_job_v1",
        "game_lock_world_drain_population_v1",
    ] {
        let function = format!("CREATE FUNCTION public.{entry_point}(");
        assert!(migration.sql.as_str().contains(&function), "{entry_point}");
    }
    Ok(())
}
