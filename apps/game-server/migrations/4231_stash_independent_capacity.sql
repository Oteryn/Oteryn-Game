-- Supply Stash balances no longer consume CharacterDepot slots.
DROP TRIGGER game_stash_capacity ON game_character_stash_balances;
DROP FUNCTION game_stash_capacity();

-- Restore the original depot-only ceiling while preserving the trigger's
-- security, search path and counter logic.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_character_depot_insert()'::regprocedure);
    shared_limit CONSTANT TEXT :=
        'IF v_count + (SELECT COALESCE(sum((quantity+99)/100),0) FROM game_character_stash_balances WHERE character_id=NEW.character_id AND world_id=NEW.world_id AND quantity>0) > 15000 THEN';
BEGIN
    IF position(shared_limit IN body) = 0 THEN
        RAISE EXCEPTION 'unexpected depot capacity owner';
    END IF;
    EXECUTE replace(body, shared_limit, 'IF v_count > 15000 THEN');
END $migration$;
