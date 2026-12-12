-- Bed reservation shares the property lock and ACL with House Management.
DO $migration$
DECLARE
    body TEXT;
    before TEXT := $old$
    -- Property -> revisions -> sleepers, in native order, including an older
    -- row in another House. The ACL writer takes property FOR UPDATE on saves.
    PERFORM 1 FROM game_house_ownership
        WHERE (world_id=p_world AND house_key=p_house)
           OR (world_id=old_world AND house_key=old_house)
        ORDER BY world_id,house_key FOR SHARE;
    SELECT owner_character_id INTO owner_id FROM game_house_ownership
        WHERE world_id=p_world AND house_key=p_house;
    IF NOT FOUND THEN RETURN 'denied'; END IF;
    IF owner_id IS DISTINCT FROM p_character THEN
        PERFORM 1 FROM game_house_acl
            WHERE world_id=p_world AND house_key=p_house AND list_id IN (-1,-2)
              AND (allow_everyone OR p_character=ANY(members))
            ORDER BY list_id FOR SHARE;
        IF NOT FOUND THEN RETURN 'denied'; END IF;
    END IF;
$old$;
    after TEXT := $current$
    -- Use the same property lock as the management writer before reading ACL.
    -- Also lock any previous sleeper's property, in native order.
    PERFORM 1 FROM game_house_properties
        WHERE (world_id=p_world AND house_key=p_house)
           OR (world_id=old_world AND house_key=old_house)
        ORDER BY world_id,house_key FOR SHARE;
    SELECT owner_character_id INTO owner_id FROM game_house_properties
        WHERE world_id=p_world AND house_key=p_house AND state IN (3,4)
          AND content_fence_operation IS NULL;
    IF NOT FOUND OR owner_id IS NULL THEN RETURN 'denied'; END IF;
    IF owner_id IS DISTINCT FROM p_character
       AND game_house_access_grant(p_world,p_house,p_character) IS NULL THEN
        RETURN 'denied';
    END IF;
$current$;
BEGIN
    body := pg_get_functiondef('game_house_bed_sleep(uuid,uuid,uuid,text,numeric,numeric,numeric,bytea,numeric,integer,integer,integer,text,integer,uuid,numeric)'::regprocedure);
    IF length(body) - length(replace(body, before, '')) <> length(before) THEN
        RAISE EXCEPTION 'expected exactly one bed sleep ACL guard';
    END IF;
    EXECUTE replace(body, before, after);
END $migration$;

-- The editor also keeps the public spell list ID. Bind its storage key
-- separately so a door's source number cannot stand in for its coordinates.
ALTER TABLE game_house_editors ADD COLUMN management_list_key TEXT;
