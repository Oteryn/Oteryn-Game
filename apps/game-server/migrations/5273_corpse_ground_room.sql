-- A Channel may have 8,192 stored corpses on its Ground (COMBAT01-CORPSES-PER-SCOPE, 64 before).
--
-- 500 players kill about 150 monsters a second and a looted body lies for some minutes, so 64 were
-- reached within seconds. game_corpse_ground_limit() is now the one place in the store that names
-- the limit; the constant of the same name in owner_timer.rs is its copy.
--
-- To count thousands of rows for every new corpse costs too much, so a Channel remembers how many
-- places are surely free. A MINT and a drop take one, also when they are refused later. A corpse
-- that leaves gives none back, and a count now and then finds those places. So the credit is never
-- too high for the writers that take, and the exact count decides when it is used up. An Instance
-- has few corpses and no row here: it is counted as before.
--
-- The callers hold the advisory lock 'oteryn:corpse-cap:' of the scope, and the row is locked by
-- the writer that takes a place until it commits. Every function that counts is VOLATILE: it sees
-- what was committed before it had the lock.
-- An older binary is safe: the triggers take the places, and the admission keeps its name.
-- Rollback: a new migration with the former functions. The table may stay.
CREATE TABLE game_corpse_ground_credits (
    world_id   UUID NOT NULL,
    channel_id UUID NOT NULL,
    -- Places that are surely free.
    credit     BIGINT NOT NULL CHECK (credit >= 0),
    -- The corpses are counted again when the credit falls to this.
    recount_at BIGINT NOT NULL CHECK (recount_at >= 0),
    PRIMARY KEY (world_id, channel_id)
) WITH (fillfactor = 50);
REVOKE ALL ON game_corpse_ground_credits FROM PUBLIC;

CREATE FUNCTION game_corpse_ground_limit() RETURNS BIGINT
LANGUAGE sql STABLE AS $$ SELECT 8192::bigint $$;

-- How many places may be taken: exact without a credit, else never too low.
CREATE FUNCTION game_corpse_ground_taken(p_world UUID,p_channel UUID,p_instance UUID) RETURNS BIGINT
LANGUAGE sql VOLATILE SECURITY DEFINER AS $$
    SELECT COALESCE(
        (SELECT game_corpse_ground_limit()-c.credit FROM game_corpse_ground_credits c
         WHERE p_instance IS NULL AND c.world_id=p_world AND c.channel_id=p_channel AND c.credit>0),
        game_corpse_ground_cap_recount(p_world,p_channel,p_instance))
$$;

CREATE FUNCTION game_corpse_ground_take(p_world UUID,p_channel UUID) RETURNS VOID
LANGUAGE plpgsql VOLATILE SECURITY DEFINER AS $$
DECLARE
    left_over BIGINT;
    count_at BIGINT;
BEGIN
    IF p_channel IS NULL THEN RETURN; END IF;
    INSERT INTO game_corpse_ground_credits AS c (world_id,channel_id,credit,recount_at)
    VALUES (p_world,p_channel,0,0)
    ON CONFLICT (world_id,channel_id) DO UPDATE SET credit=greatest(c.credit-1,0)
    RETURNING c.credit,c.recount_at INTO left_over,count_at;
    IF left_over > count_at THEN RETURN; END IF;
    -- The corpse that takes this place may not be on the Ground yet, so it is taken off here.
    left_over := greatest(game_corpse_ground_limit()
        -game_corpse_ground_cap_recount(p_world,p_channel,NULL)-1,0);
    -- After an eighth of the free places the count is made again: rarely, and before the places
    -- that others left free are missed.
    UPDATE game_corpse_ground_credits SET credit=left_over,recount_at=left_over-left_over/8
    WHERE world_id=p_world AND channel_id=p_channel;
END $$;

-- The body of a player has no place in this limit (3889).
CREATE FUNCTION game_corpse_ground_take_minted() RETURNS TRIGGER
LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
    PERFORM game_corpse_ground_take(NEW.death_world_id,NEW.death_channel_id);
    RETURN NULL;
END $$;

DO $migration$
DECLARE
    f TEXT;
    body TEXT;
    original TEXT;
BEGIN
    body := pg_get_functiondef('game_corpse_ground_admits(uuid,uuid,uuid,text,text)'::regprocedure);
    original := 'game_corpse_ground_cap_recount(p_world,p_channel,p_instance)<64';
    IF (length(body)-length(replace(body,original,'')))/length(original) <> 1 THEN
        RAISE EXCEPTION 'the corpse limit is admitted in another way';
    END IF;
    -- pg_get_functiondef keeps the search path and the privileges.
    EXECUTE replace(body,original,
        'game_corpse_ground_taken(p_world,p_channel,p_instance)<game_corpse_ground_limit()');

    body := pg_get_functiondef('game_item_loop_line_admit()'::regprocedure);
    original := 'IF EXISTS (SELECT 1 FROM game_item_instances dropped';
    IF (length(body)-length(replace(body,original,'')))/length(original) <> 1 THEN
        RAISE EXCEPTION 'the drop of a corpse is admitted in another way';
    END IF;
    EXECUTE replace(body,original,
        'PERFORM game_corpse_ground_take(r.world_id,r.channel_id);
        '||original);

    FOREACH f IN ARRAY ARRAY['game_corpse_ground_limit()','game_corpse_ground_taken(uuid,uuid,uuid)',
                             'game_corpse_ground_take(uuid,uuid)','game_corpse_ground_take_minted()'] LOOP
        EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp',f,current_schema());
        EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC',f);
    END LOOP;
    -- Those that the statements and the admission of the runtime call by themselves.
    GRANT EXECUTE ON FUNCTION game_corpse_ground_limit(),game_corpse_ground_taken(uuid,uuid,uuid),
        game_corpse_ground_take(uuid,uuid) TO oteryn_game_runtime,oteryn_game_control;
END
$migration$;

CREATE TRIGGER game_item_mint_receipt_takes_corpse_place
AFTER INSERT ON game_item_mint_receipts FOR EACH ROW
WHEN (NEW.loot_purpose_key='CORPSE_MATERIALIZATION' AND NEW.draw_ordinal=0
      AND NEW.loot_table_family IS DISTINCT FROM 'PlayerDeath' AND NEW.death_channel_id IS NOT NULL)
EXECUTE FUNCTION game_corpse_ground_take_minted();
