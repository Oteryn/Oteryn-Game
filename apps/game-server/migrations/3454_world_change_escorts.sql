-- Each saved World occurrence admits one escort and at most one return.
CREATE TABLE game_world_change_escort_actions (
    world_id UUID NOT NULL,
    reset_epoch NUMERIC(20,0) NOT NULL,
    change_key TEXT NOT NULL CHECK (octet_length(change_key) BETWEEN 1 AND 128),
    returned BOOLEAN NOT NULL,
    character_id UUID NOT NULL,
    cause_id UUID NOT NULL,
    cause_ordinal NUMERIC(20,0) NOT NULL CHECK (cause_ordinal BETWEEN 1 AND 18446744073709551615),
    transition_key TEXT NOT NULL,
    item_instance_id UUID REFERENCES game_item_instances(item_instance_id),
    proof BYTEA,
    created_xact_id XID8 NOT NULL DEFAULT pg_current_xact_id(),
    PRIMARY KEY (world_id, reset_epoch, change_key, returned),
    UNIQUE (character_id, cause_id, cause_ordinal, transition_key),
    FOREIGN KEY (world_id, reset_epoch) REFERENCES game_world_change_days(world_id, reset_epoch),
    FOREIGN KEY (character_id, cause_id, cause_ordinal, transition_key)
        REFERENCES game_character_quest_receipts(character_id, cause_id, cause_ordinal, transition_key)
        DEFERRABLE INITIALLY DEFERRED,
    CHECK ((returned AND item_instance_id IS NULL AND proof IS NULL)
        OR (NOT returned AND item_instance_id IS NOT NULL AND octet_length(proof) BETWEEN 1 AND 16384 AND proof IS NOT NULL))
);
CREATE INDEX game_world_change_escort_item ON game_world_change_escort_actions(item_instance_id);
CREATE TRIGGER game_world_change_escort_immutable
    BEFORE UPDATE OR DELETE ON game_world_change_escort_actions
    FOR EACH ROW EXECUTE FUNCTION game_world_reset_history_immutable();
CREATE TRIGGER game_world_change_escort_no_truncate
    BEFORE TRUNCATE ON game_world_change_escort_actions
    FOR EACH STATEMENT EXECUTE FUNCTION game_item_reject_truncate();
CREATE FUNCTION game_world_change_escort_complete() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.created_xact_id <> pg_current_xact_id() OR NOT EXISTS (
        SELECT 1 FROM game_character_quest_receipts q
        WHERE (q.character_id,q.cause_id,q.cause_ordinal,q.transition_key) =
              (NEW.character_id,NEW.cause_id,NEW.cause_ordinal,NEW.transition_key)
          AND q.created_xact_id = pg_current_xact_id() AND q.cause_kind = 'command'
    ) THEN
        RAISE EXCEPTION 'World escort lacks its atomic quest receipt' USING ERRCODE='23514';
    END IF;
    IF NEW.returned AND NOT EXISTS (
        SELECT 1 FROM game_world_change_escort_actions a
        WHERE (a.world_id,a.reset_epoch,a.change_key,a.character_id) =
              (NEW.world_id,NEW.reset_epoch,NEW.change_key,NEW.character_id)
          AND NOT a.returned
    ) THEN
        RAISE EXCEPTION 'World escort return must match its claimant' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END $$;
CREATE CONSTRAINT TRIGGER game_world_change_escort_complete
    AFTER INSERT ON game_world_change_escort_actions
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_world_change_escort_complete();
DO $migration$ BEGIN
    EXECUTE format('ALTER FUNCTION game_world_change_escort_complete() SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $migration$;
REVOKE ALL ON FUNCTION game_world_change_escort_complete() FROM PUBLIC;
REVOKE ALL ON game_world_change_escort_actions FROM PUBLIC;
GRANT SELECT, INSERT ON game_world_change_escort_actions TO oteryn_game_runtime;
GRANT SELECT ON game_world_change_escort_actions TO oteryn_game_control;
