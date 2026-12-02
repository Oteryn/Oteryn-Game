-- Preserve the existing migration 3546 checksum while preparing its replacement.
DO $migration$
DECLARE
    item_anchor CONSTANT TEXT := 'NEW.plan->>''carried_item'' IS DISTINCT FROM ''oteryn:item.tibia.i19205''';
    body TEXT;
BEGIN
    -- Databases that already applied 3546 retain their installed function.
    IF EXISTS (SELECT 1 FROM _sqlx_migrations WHERE version = 3546 AND success) THEN
        RETURN;
    END IF;

    body := pg_get_functiondef('game_quest_carried_use_complete()'::regprocedure);
    IF length(body) - length(replace(body, item_anchor, '')) <> length(item_anchor) THEN
        RAISE EXCEPTION 'expected one retained item predicate before migration 3546';
    END IF;

    -- The parentheses keep the inner CASE THEN inside the surrounding PL/pgSQL IF.
    EXECUTE replace(body, item_anchor, '(' || item_anchor || ')');
END $migration$;
