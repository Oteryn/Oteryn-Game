-- Each output belongs to one actuation. Replaying the character receipt must
-- neither mint the set again nor require the original Ground rows to survive.
CREATE TABLE game_quest_ground_outputs (
 character_id uuid NOT NULL, cause_id uuid NOT NULL, cause_ordinal numeric NOT NULL,
 transition_key text NOT NULL, output_index smallint NOT NULL,
 output_count smallint NOT NULL CHECK (output_count BETWEEN 1 AND 8),
 CHECK (output_index BETWEEN 1 AND output_count),
 transaction_id uuid NOT NULL UNIQUE, item_instance_id uuid NOT NULL UNIQUE,
 world_id uuid NOT NULL, channel_id uuid NOT NULL, ownership_generation numeric NOT NULL,
 spatial_position bytea NOT NULL, map_revision text NOT NULL,
 content_revision text NOT NULL, placement_context bytea NOT NULL,
 definition_key text NOT NULL, definition_revision text NOT NULL,
 quantity integer NOT NULL CHECK (quantity BETWEEN 1 AND 100),
 created_xact_id xid8 NOT NULL DEFAULT pg_current_xact_id() CHECK (created_xact_id=pg_current_xact_id()),
 PRIMARY KEY(character_id,cause_id,cause_ordinal,transition_key,output_index),
 FOREIGN KEY(character_id,cause_id,cause_ordinal,transition_key)
 REFERENCES game_character_quest_receipts DEFERRABLE INITIALLY DEFERRED
);
CREATE TRIGGER game_quest_ground_outputs_immutable BEFORE UPDATE OR DELETE ON game_quest_ground_outputs
 FOR EACH ROW EXECUTE FUNCTION game_item_immutable();
CREATE TRIGGER game_quest_ground_outputs_no_truncate BEFORE TRUNCATE ON game_quest_ground_outputs
 EXECUTE FUNCTION game_item_reject_truncate();
REVOKE ALL ON game_quest_ground_outputs FROM PUBLIC;
GRANT SELECT,INSERT ON game_quest_ground_outputs TO oteryn_game_runtime;
GRANT SELECT ON game_quest_ground_outputs TO oteryn_game_control;

CREATE FUNCTION game_quest_ground_output_matches(i game_item_instances, g game_item_ground_locations)
RETURNS BOOLEAN LANGUAGE sql STABLE SET search_path FROM CURRENT AS $$
 SELECT EXISTS (
   SELECT 1 FROM game_quest_ground_outputs o
   WHERE o.transaction_id=i.minted_transaction_id AND o.created_xact_id=pg_current_xact_id()
     AND o.item_instance_id=i.item_instance_id AND o.world_id=i.world_id
     AND o.definition_key=i.definition_production_key AND o.definition_revision=i.definition_revision_ref
     AND i.definition_family='Item' AND i.lifecycle=1 AND i.quantity=o.quantity
     AND i.state_revision=1 AND i.last_transaction_id IS NULL
     AND g.item_instance_id=i.item_instance_id AND g.world_id=i.world_id
     AND g.corpse_ref=convert_to('OTERYN_ITEM_LOOP_DROP/v1:','UTF8') || uuid_send(i.item_instance_id)
     AND g.channel_id=o.channel_id AND g.scope_kind=1 AND g.instance_id IS NULL
     AND g.runtime_scope_ownership_generation=o.ownership_generation
     AND g.spatial_position=o.spatial_position AND g.map_revision=o.map_revision
     AND g.content_revision=o.content_revision AND g.native_room_placement_context=o.placement_context
 )
$$;

CREATE FUNCTION game_quest_ground_output_complete() RETURNS trigger
LANGUAGE plpgsql SET search_path FROM CURRENT AS $$
BEGIN
 IF NOT EXISTS (
   SELECT 1 FROM game_item_instances i
   JOIN game_item_ground_locations g USING(item_instance_id,world_id)
   WHERE i.item_instance_id=NEW.item_instance_id AND game_quest_ground_output_matches(i,g)
 ) OR NEW.output_count <> (
   SELECT count(*) FROM game_quest_ground_outputs o
   JOIN game_character_quest_receipts r USING(character_id,cause_id,cause_ordinal,transition_key)
   WHERE (o.character_id,o.cause_id,o.cause_ordinal,o.transition_key)=
         (NEW.character_id,NEW.cause_id,NEW.cause_ordinal,NEW.transition_key)
     AND r.created_xact_id=pg_current_xact_id() AND o.created_xact_id=r.created_xact_id
 ) THEN
   RAISE EXCEPTION 'incomplete quest Ground outputs' USING ERRCODE='23514';
 END IF;
 RETURN NULL;
END
$$;
CREATE CONSTRAINT TRIGGER game_quest_ground_output_complete
AFTER INSERT ON game_quest_ground_outputs DEFERRABLE INITIALLY DEFERRED
FOR EACH ROW EXECUTE FUNCTION game_quest_ground_output_complete();

DO $migration$
DECLARE name TEXT; body TEXT; arm TEXT; begin_at INT;
BEGIN
 FOREACH name IN ARRAY ARRAY['game_item_ground_insertion_guard','game_item_mint_consistency_guard'] LOOP
   body := pg_get_functiondef((name||'()')::regprocedure);
   begin_at := regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
   IF begin_at=0 THEN RAISE EXCEPTION 'unexpected Ground output proof body: %',name; END IF;
   IF name='game_item_ground_insertion_guard' THEN
     arm := $arm$
     IF EXISTS(SELECT 1 FROM game_item_instances i WHERE i.item_instance_id=NEW.item_instance_id
          AND game_quest_ground_output_matches(i,NEW)) THEN RETURN NULL; END IF;
$arm$;
   ELSE
     arm := $arm$
     IF EXISTS(SELECT 1 FROM game_item_ground_locations g WHERE g.item_instance_id=NEW.item_instance_id
          AND game_quest_ground_output_matches(NEW,g)) THEN RETURN NULL; END IF;
$arm$;
   END IF;
   EXECUTE overlay(body placing E'BEGIN\n'||arm from begin_at for 5);
 END LOOP;
 EXECUTE format('ALTER FUNCTION game_quest_ground_output_matches(game_item_instances,game_item_ground_locations) SET search_path=pg_catalog,%I,pg_temp',current_schema());
 EXECUTE format('ALTER FUNCTION game_quest_ground_output_complete() SET search_path=pg_catalog,%I,pg_temp',current_schema());
END
$migration$;

REVOKE ALL ON FUNCTION game_quest_ground_output_matches(game_item_instances,game_item_ground_locations) FROM PUBLIC;
REVOKE ALL ON FUNCTION game_quest_ground_output_complete() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_quest_ground_output_matches(game_item_instances,game_item_ground_locations) TO oteryn_game_runtime;
GRANT EXECUTE ON FUNCTION game_quest_ground_output_complete() TO oteryn_game_runtime;
