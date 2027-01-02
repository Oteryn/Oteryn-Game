//! A later migration cannot silently drop an admitted reset proof arm (D1453).

#[test]
fn world_reset_migration_preserves_the_latest_guard_definitions()
-> Result<(), Box<dyn std::error::Error>> {
    let reset = oteryn_gameplay_durability::GAME_MIGRATOR
        .iter()
        .find(|migration| migration.version == 148)
        .ok_or("allocated reset migration")?;
    for guard in [
        "game_item_decay_retire_consistency_guard",
        "game_item_instance_change_proven",
        "game_item_ground_removal_proven",
        "game_item_corpse_entry_removal_proven",
    ] {
        assert!(reset.sql.as_str().contains(guard));
        for later in oteryn_gameplay_durability::GAME_MIGRATOR
            .iter()
            .filter(|migration| migration.version > 148)
        {
            if later.sql.as_str().contains(&format!("FUNCTION {guard}(")) {
                assert!(
                    later.sql.as_str().contains("game_world_reset_item_proven"),
                    "migration {} replaces {guard} without the reset arm",
                    later.version
                );
            }
        }
    }
    assert!(reset.sql.as_str().contains("pg_get_functiondef"));
    assert!(
        reset
            .sql
            .as_str()
            .contains("SECURITY DEFINER SET search_path")
    );
    Ok(())
}

#[test]
fn death_tree_retirement_adds_private_source_proofs_without_replacing_authority_checks()
-> Result<(), Box<dyn std::error::Error>> {
    let migration = oteryn_gameplay_durability::GAME_MIGRATOR
        .iter()
        .find(|migration| migration.version == 2805)
        .ok_or("death tree retirement migration")?;
    let sql = migration.sql.as_str();
    for guard in [
        "game_world_reset_item_proven",
        "game_activity_retirement_item_proven",
    ] {
        assert!(sql.contains(&format!("'{guard}(uuid)'")));
        assert!(!sql.contains(&format!("CREATE OR REPLACE FUNCTION {guard}")));
    }
    for invariant in [
        "pg_get_functiondef(to_regprocedure(f))",
        "NOT game_player_death_retirement_entry_proven(p_item)",
        "parent.created_xact_id=pg_current_xact_id()",
        "root.created_xact_id=pg_current_xact_id()",
        "root.fence_scope_ownership_generation",
        "root.activity_handoff_id,root.activity_ownership_generation",
        "root.reset_epoch,root.retirement_binding,root.target_digest",
        "CASE d.source_slot WHEN 9 THEN 8 WHEN 0 THEN 7 ELSE 1 END",
        "CASE d.source_slot WHEN 9 THEN 500 WHEN 0 THEN 499 ELSE 20 END",
        "d.source_slot NOT IN(6,10) OR root_item.definition_production_key IN(",
        "REVOKE ALL ON game_player_death_retirement_edges FROM PUBLIC,oteryn_game_runtime,oteryn_game_control",
        "SECURITY DEFINER SET search_path=pg_catalog,%I,pg_temp",
    ] {
        assert!(
            sql.contains(invariant),
            "missing retirement proof invariant: {invariant}"
        );
    }
    assert!(!sql.contains("GRANT INSERT ON game_player_death_retirement_edges"));
    assert!(!sql.contains("DISABLE TRIGGER"));
    for key in *super::ground_step::EQUIPPED_QUIVERS {
        assert!(sql.contains(key), "missing admitted equipped quiver: {key}");
    }
    Ok(())
}

#[test]
fn death_tree_retirement_preserves_the_existing_corpse_capacity()
-> Result<(), Box<dyn std::error::Error>> {
    let corpse_max = crate::foundation::loot_data::CORPSE_CONTAINER_ENTRIES_MAX;
    // Migrations 0242 and 2805 are history at the earlier 30-entry bound; CORPSE48
    // (owner 2026-11-17) migration 2970 installs the current bound in both places.
    let corpse_capacity = oteryn_gameplay_durability::GAME_MIGRATOR
        .iter()
        .find(|migration| migration.version == 242)
        .ok_or("corpse capacity migration")?;
    assert_eq!(
        corpse_capacity
            .sql
            .as_str()
            .matches("CHECK (placement_ordinal BETWEEN 1 AND 30)")
            .count(),
        2
    );
    let retirement = oteryn_gameplay_durability::GAME_MIGRATOR
        .iter()
        .find(|migration| migration.version == 2805)
        .ok_or("death tree retirement migration")?;
    assert!(
        retirement
            .sql
            .as_str()
            .contains("AND (cause_kind<>''CORPSE_DECAY'' OR placement_ordinal<=30))")
    );
    let current = oteryn_gameplay_durability::GAME_MIGRATOR
        .iter()
        .find(|migration| migration.version == 2970)
        .ok_or("corpse 48 migration")?;
    assert!(current.sql.as_str().contains(&format!(
        "AND (cause_kind<>''CORPSE_DECAY'' OR placement_ordinal<={corpse_max}))"
    )));
    assert!(current.sql.as_str().contains(&format!(
        "'NEW.parent_item_instance_id) > {corpse_max} THEN'"
    )));
    assert!(
        retirement
            .sql
            .as_str()
            .contains(&format!("placement_ordinal BETWEEN 1 AND {}", u64::MAX))
    );
    Ok(())
}

#[test]
fn death_tree_bounds_remain_compulsory_at_both_terminal_root_proofs()
-> Result<(), Box<dyn std::error::Error>> {
    let migrations = &oteryn_gameplay_durability::GAME_MIGRATOR;
    let retirement = migrations
        .iter()
        .find(|migration| migration.version == 2805)
        .ok_or("death tree retirement migration")?;
    let sql = retirement.sql.as_str();
    let entry = sql
        .split_once("CREATE FUNCTION game_player_death_retirement_entry_proven(")
        .and_then(|(_, rest)| rest.split_once("$proof$;"))
        .map(|(body, _)| body)
        .ok_or("per-entry proof body")?;
    assert!(!entry.contains("count(*)"));
    assert!(!entry.contains("GROUP BY"));
    let gate = sql
        .split_once("root_gate:=$root_gate$")
        .and_then(|(_, rest)| rest.split_once("$root_gate$;"))
        .map(|(body, _)| body)
        .ok_or("terminal root bounds gate")?;
    assert!(gate.contains("IF r.placement_ordinal IS NULL THEN\n  IF NOT game_player_death_retirement_root_bounds_proven(p_item) THEN"));
    assert!(gate.contains("USING ERRCODE='23514'"));
    assert!(sql.contains("receipt_lookup||root_gate"));
    for (version, proof) in [
        (148, "game_world_reset_item_proven"),
        (630, "game_activity_retirement_item_proven"),
    ] {
        let installed = migrations
            .iter()
            .find(|migration| migration.version == version)
            .ok_or("installed terminal retirement proof")?;
        let definition = installed
            .sql
            .as_str()
            .split_once(&format!("CREATE FUNCTION {proof}("))
            .and_then(|(_, rest)| rest.split_once("END $$;"))
            .map(|(body, _)| body)
            .ok_or("terminal proof definition")?;
        assert!(definition.contains("created_xact_id=pg_current_xact_id()"));
        assert_eq!(
            definition
                .matches("IF NOT FOUND THEN RETURN FALSE; END IF;")
                .count(),
            1,
            "root bounds follow the exact current-transaction receipt lookup"
        );
        assert!(
            installed
                .sql
                .as_str()
                .contains("'game_item_decay_retire_consistency_guard'")
        );
        assert!(sql.contains(&format!("'{proof}(uuid)'")));
    }
    let receipts = migrations
        .iter()
        .find(|migration| migration.version == 15)
        .ok_or("retirement receipt trigger migration")?;
    assert!(receipts.sql.as_str().contains(
        "CREATE CONSTRAINT TRIGGER game_item_decay_retire_consistent\n    AFTER INSERT ON game_item_decay_retire_receipts\n    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW\n    EXECUTE FUNCTION game_item_decay_retire_consistency_guard();"
    ));
    Ok(())
}
