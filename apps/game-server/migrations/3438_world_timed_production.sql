-- The World/event/cycle row serializes Channels, including the last shipment.
CREATE TABLE game_world_production (
    world_id uuid NOT NULL,
    event_key text NOT NULL,
    cycle integer NOT NULL,
    state jsonb NOT NULL CHECK (jsonb_typeof(state) = 'object'),
    PRIMARY KEY (world_id, event_key, cycle)
);
CREATE TABLE game_world_production_actions (
    world_id uuid NOT NULL,
    event_key text NOT NULL,
    cycle integer NOT NULL,
    character_id uuid NOT NULL,
    game_session_id uuid NOT NULL,
    command_id numeric(20,0) NOT NULL CHECK (command_id > 0),
    transition_key text NOT NULL,
    reset_epoch numeric(20,0) NOT NULL,
    batch integer NOT NULL CHECK (batch >= 0),
    action text NOT NULL,
    created_xact_id xid8 NOT NULL DEFAULT pg_current_xact_id(),
    PRIMARY KEY (game_session_id, command_id),
    FOREIGN KEY (world_id, event_key, cycle) REFERENCES game_world_production,
    FOREIGN KEY (character_id, game_session_id, command_id, transition_key)
      REFERENCES game_character_quest_receipts(character_id, cause_id, cause_ordinal, transition_key)
      DEFERRABLE INITIALLY DEFERRED
);
CREATE INDEX game_world_production_actions_character
    ON game_world_production_actions (world_id, event_key, cycle, character_id, action, reset_epoch);
CREATE TRIGGER game_world_production_actions_immutable BEFORE UPDATE OR DELETE
    ON game_world_production_actions FOR EACH ROW EXECUTE FUNCTION game_item_immutable();

REVOKE ALL ON game_world_production, game_world_production_actions FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_world_production TO oteryn_game_runtime;
GRANT SELECT, INSERT ON game_world_production_actions TO oteryn_game_runtime;
GRANT SELECT ON game_world_production, game_world_production_actions TO oteryn_game_control;

-- Reuse the carried custody proof, requiring the same atomic World action.
DO $migration$
DECLARE body text; needle text := 'r.cause_kind=''use''';
BEGIN
    body := pg_get_functiondef('game_quest_callback_complete()'::regprocedure);
    IF (length(body) - length(replace(body, needle, ''))) / length(needle) <> 1 THEN
        RAISE EXCEPTION 'missing or ambiguous carried quest USE proof arm';
    END IF;
    EXECUTE replace(body, needle, $arm$
      (r.cause_kind='use' OR (r.cause_kind='command'
       AND r.quest_key='oteryn:quest.authored.annual_autumn_vintage'
       AND EXISTS (
         SELECT 1 FROM game_world_production_actions a
         WHERE a.game_session_id=NEW.cause_id AND a.command_id=NEW.cause_ordinal
           AND a.character_id=NEW.character_id AND a.transition_key=NEW.transition_key
           AND a.world_id=(NEW.before_item->>'world_id')::uuid AND a.event_key='autumn_vintage'
           AND NEW.quantity=1 AND NEW.replacement IS NULL
           AND a.created_xact_id=pg_current_xact_id() AND a.action='deposit'
           AND NEW.before_item->>'definition_production_key'='oteryn:item.tibia.i12252'
       )))$arm$);
END $migration$;
