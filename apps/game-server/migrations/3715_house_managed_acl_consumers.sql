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
    -- As in House Management, lock the owning guild before its property.
    -- Recheck the discovered tenure under the ordered property locks.
    SELECT owner_guild_id INTO owner_id FROM game_house_properties
        WHERE world_id=p_world AND house_key=p_house;
    IF owner_id IS NOT NULL THEN
        PERFORM 1 FROM game_guilds WHERE guild_id=owner_id FOR SHARE;
        PERFORM 1 FROM game_guild_members
            WHERE guild_id=owner_id AND character_id=p_character FOR SHARE;
    END IF;
    PERFORM 1 FROM game_house_properties
        WHERE (world_id=p_world AND house_key=p_house)
           OR (world_id=old_world AND house_key=old_house)
        ORDER BY world_id,house_key FOR SHARE;
    IF NOT EXISTS (
        SELECT 1 FROM game_house_properties
        WHERE world_id=p_world AND house_key=p_house AND state IN (3,4)
          AND owner_guild_id IS NOT DISTINCT FROM owner_id
    ) THEN RETURN 'denied'; END IF;
    PERFORM 1 FROM game_house_access(p_world,p_house,p_character)
        WHERE role IN ('OWNER','SUBOWNER','GUEST') AND NOT content_fenced;
    IF NOT FOUND THEN RETURN 'denied'; END IF;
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
