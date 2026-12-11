#[test]
fn terminal_session_writers_close_pending_coin_use_in_the_same_transaction() -> std::io::Result<()>
{
    let migration = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/migrations/3706_terminal_coin_use_receipts.sql"
    ))?;
    let sql = migration.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(sql.contains(
        "AFTER UPDATE OF session_state ON public.game_durability_reconnect_sessions FOR EACH ROW"
    ));
    assert!(sql.contains("WHEN (OLD.session_state IN (1, 2) AND NEW.session_state = 3)"));
    assert!(sql.contains("EXECUTE FUNCTION game_close_terminal_coin_use()"));
    assert!(sql.contains(
        "UPDATE public.game_coin_exchange_receipts SET result = 2 WHERE game_session_id = NEW.game_session_id"
    ));
    assert!(sql.contains(
        "AND character_id = NEW.character_id AND world_id = NEW.world_id AND item_source IS NOT NULL AND result = 0"
    ));
    assert!(sql.contains(
        "UPDATE public.game_coin_exchange_receipts r SET result = 2 \
         FROM public.game_durability_reconnect_sessions s \
         WHERE r.result = 0 AND r.item_source IS NOT NULL \
         AND s.game_session_id = r.game_session_id AND s.character_id = r.character_id \
         AND s.world_id = r.world_id AND s.session_state = 3;"
    ));

    let offline = include_str!("../../../migrations/3673_offline_world_admin.sql");
    assert!(
        offline.contains("UPDATE public.game_durability_reconnect_sessions s SET session_state=3")
    );
    let reset = include_str!(
        "../../../../../crates/gameplay/durability/src/durability/fresh_admission/retired_holder_release.rs"
    );
    assert!(reset.contains("store.release_current_claims(current, now, &account).await?"));
    let terminal = include_str!(
        "../../../../../crates/gameplay/durability/src/durability/fresh_admission/terminal_release.rs"
    );
    assert!(terminal.contains("store.write_terminal_effect(&mut tx, current,"));
    let release = include_str!(
        "../../../../../crates/gameplay/durability/src/durability/fresh_admission/offline_terminal.rs"
    );
    assert!(release.contains("UPDATE game_durability_reconnect_sessions SET session_state = 3"));
    Ok(())
}
