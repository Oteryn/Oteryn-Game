-- A player's body is the dead human i4240. Its source chain (migration 3329,
-- Crystal 201189f8 items.xml:13237,13243,13248) lasts 20 + 20 + 20 minutes, and
-- the mint already schedules those stages. The retirement deadline looked its
-- lifetime up by the loot key `oteryn:death.<occurrence>`, found none and used
-- the 60 s default, so it came due long before the terminal stage.
-- The deadline is computed on read: a player corpse already on the ground takes
-- the full lifetime at once. One minted without a stage schedule keeps 60 s.
DO $player_corpse_decay_deadline$
DECLARE
    body TEXT := pg_get_functiondef('game_corpse_retirement_deadline(uuid)'::regprocedure);
    anchor CONSTANT TEXT := 'CASE WHEN m.ordinary_corpse_policy THEN '
        'game_source_corpse_durations_v1(m.loot_table_production_key)';
    replacement CONSTANT TEXT := 'CASE WHEN m.loot_table_family=''PlayerDeath'' THEN '
        'game_source_corpse_durations_v1(''oteryn:item.tibia.i4240'')'
        ' WHEN m.ordinary_corpse_policy THEN '
        'game_source_corpse_durations_v1(m.loot_table_production_key)';
BEGIN
    IF strpos(body, replacement) > 0 THEN
        RETURN;
    END IF;
    IF game_source_corpse_durations_v1('oteryn:item.tibia.i4240')
        IS DISTINCT FROM ARRAY[1200000,1200000,1200000]::BIGINT[] THEN
        RAISE EXCEPTION 'Player corpse source lifetime changed';
    END IF;
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'Corpse retirement policy dispatcher changed';
    END IF;
    -- pg_get_functiondef keeps the installed search path and privileges.
    EXECUTE replace(body, anchor, replacement);
END $player_corpse_decay_deadline$;
