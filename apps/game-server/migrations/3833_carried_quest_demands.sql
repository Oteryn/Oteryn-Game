CREATE TABLE game_carried_quest_demands (
    item_instance_id UUID PRIMARY KEY REFERENCES game_item_instances,
    quest_key TEXT NOT NULL,
    character_id UUID NOT NULL REFERENCES game_character_roots,
    world_id UUID NOT NULL,
    season INTEGER NOT NULL,
    issued_session UUID NOT NULL,
    issued_command NUMERIC(20,0) NOT NULL,
    UNIQUE (issued_session, issued_command),
    satisfied SMALLINT NOT NULL DEFAULT 0 CHECK(satisfied >= 0),
    remaining SMALLINT NOT NULL DEFAULT 1 CHECK(remaining > 0),
    ready_at_ms BIGINT NOT NULL,
    attentive_until_ms BIGINT NOT NULL DEFAULT 0,
    returned_at TIMESTAMPTZ,
    UNIQUE (character_id, quest_key, season)
);
CREATE INDEX game_carried_quest_return_goal
    ON game_carried_quest_demands(world_id, quest_key, season, returned_at)
    WHERE returned_at IS NOT NULL;
REVOKE ALL ON game_carried_quest_demands FROM PUBLIC;
GRANT SELECT ON game_carried_quest_demands TO oteryn_game_control;
GRANT SELECT, INSERT ON game_carried_quest_demands TO oteryn_game_runtime;
GRANT UPDATE (satisfied, remaining, ready_at_ms, attentive_until_ms, returned_at)
    ON game_carried_quest_demands TO oteryn_game_runtime;

-- Carried demand exchanges keep the existing full-capacity proof for the
-- source container, including backpacks with more than twenty slots.
DO $migration$
DECLARE prior TEXT;
BEGIN
    SELECT pg_get_expr(conbin,conrelid) INTO STRICT prior FROM pg_constraint
    WHERE conrelid='game_item_consume_transform_records'::regclass
      AND conname='game_item_consume_transform_records_parent_capacity_check';
    ALTER TABLE game_item_consume_transform_records
        DROP CONSTRAINT game_item_consume_transform_records_parent_capacity_check;
    EXECUTE format('ALTER TABLE game_item_consume_transform_records
        ADD CONSTRAINT game_item_consume_transform_records_parent_capacity_check
        CHECK ((%s) OR (recipe=''oteryn:carried-quest-demand.v1'' AND source_kind IN(1,4) AND parent_capacity>0))', prior);
END $migration$;
