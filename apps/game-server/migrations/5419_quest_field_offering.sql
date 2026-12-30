-- Unlike a dropped object, a conjured field has a caster and an immutable
-- schedule. Only the original live stage may fund a field offering.
CREATE FUNCTION game_quest_live_field(i game_item_instances)
RETURNS boolean LANGUAGE sql VOLATILE SET search_path FROM CURRENT AS $$
 SELECT i.quantity=1 AND i.lifecycle=1 AND EXISTS (
   SELECT 1 FROM game_spell_field_temporal_schedules s
   JOIN game_spell_item_lines l ON l.transaction_id=s.source_transaction_id AND l.ordinal=s.source_ordinal
   WHERE s.item_instance_id=i.item_instance_id AND s.source_stage=1
     AND s.definition_production_key=i.definition_production_key AND s.definition_revision=i.definition_revision_ref
     AND s.source_transaction_id=i.minted_transaction_id
     AND l.item_instance_id=s.item_instance_id AND l.operation_kind=1
     AND s.expires_at_unix_ms>floor(extract(epoch FROM clock_timestamp())*1000)::bigint
     AND NOT EXISTS(SELECT 1 FROM game_spell_field_temporal_receipts r WHERE r.item_instance_id=i.item_instance_id)
 )
$$;
REVOKE ALL ON FUNCTION game_quest_live_field(game_item_instances) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_quest_live_field(game_item_instances) TO oteryn_game_runtime;

DO $migration$
DECLARE body text; original text := '(NEW.cause_ordinal>0 AND game_item_loop_drop_ref(g.corpse_ref))';
BEGIN
 body:=pg_get_functiondef('game_quest_callback_admit()'::regprocedure);
 IF strpos(body,original)=0 THEN RAISE EXCEPTION 'unexpected quest Ground admission'; END IF;
 EXECUTE replace(body,original,original||$arm$ OR (
     NEW.cause_ordinal>0 AND NEW.quantity=1
     AND convert_from(NEW.proof,'UTF8')::jsonb #>> '{callback,effects,elemental_gate,field}'=i.definition_production_key
     AND game_quest_live_field(i)
     AND EXISTS (
       SELECT 1 FROM jsonb_array_elements(convert_from(NEW.proof,'UTF8')::jsonb #> '{callback,offerings}') o
       WHERE o->>'item'=i.definition_production_key AND o->>'count'='1'
         AND g.spatial_position=int4send((o#>>'{position,x}')::integer)
              ||int4send((o#>>'{position,y}')::integer)||int2send((-(o#>>'{position,floor}')::integer)::smallint)
     )
 )$arm$);
 EXECUTE format('ALTER FUNCTION game_quest_live_field(game_item_instances) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END
$migration$;
