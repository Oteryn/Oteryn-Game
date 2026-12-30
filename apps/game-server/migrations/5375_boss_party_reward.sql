-- A private item for each admitted fighter does not entitle a player
-- below the normal contribution threshold to the rest of the boss loot.
ALTER TABLE game_boss_reward_deaths
    ADD COLUMN party_item text CHECK (octet_length(party_item) BETWEEN 1 AND 512);
DO $party$
DECLARE
    body text := pg_get_functiondef('game_boss_reward_death_complete()'::regprocedure);
    anchor constant text := 'IF c.eligible IS DISTINCT FROM (c.character_id=ANY(recipients)) THEN';
BEGIN
    IF (length(body)-length(replace(body,anchor,''))) / length(anchor) <> 1 THEN
        RAISE EXCEPTION 'boss reward participant guard changed';
    END IF;
    EXECUTE replace(body, anchor, $guard$
        IF NEW.party_item IS NOT NULL AND NEW.settlement_outcome <> 2 THEN
            IF (SELECT count(*) FROM game_boss_reward_items i
                WHERE (i.character_id,i.world_id,i.death_id)=(c.character_id,c.world_id,c.death_id)
                AND i.definition_production_key=NEW.party_item AND i.quantity=1
                AND i.parent_item_ordinal IS NULL) <> 1
                OR (NOT (c.character_id=ANY(recipients)) AND c.item_count<>1) THEN
                RAISE EXCEPTION 'invalid party reward' USING ERRCODE='23514';
            END IF;
        END IF;
        IF c.eligible IS DISTINCT FROM (NEW.party_item IS NOT NULL OR c.character_id=ANY(recipients)) THEN
    $guard$);
END $party$;
