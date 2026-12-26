-- Two worn items act on their user from their own equipment slot and stay there: Ferumbras'
-- amulet from the necklace (2) and the claw of the Noxious Spawn from the ring (9). Their
-- receipt is also the only record of the wait before the next use.
DO $migration$
DECLARE body TEXT; edit RECORD;
BEGIN
 SELECT pg_get_expr(conbin,conrelid) INTO STRICT body FROM pg_constraint
  WHERE conrelid='game_item_consume_transform_records'::regclass AND conname='game_item_action_source_custody';
 ALTER TABLE game_item_consume_transform_records DROP CONSTRAINT game_item_action_source_custody;
 EXECUTE 'ALTER TABLE game_item_consume_transform_records ADD CONSTRAINT game_item_action_source_custody CHECK ('
   ||body||$shape$ OR coalesce(source_kind=2 AND parent_item_instance_id IS NULL AND NOT consume_source
     AND effects @> '{"kind":"consume_effect","require_head":false}'::jsonb
     AND effects->'personal'->'worn'->>'slot'=source_ordinal::text
     AND (source_ordinal,before_item->>'definition_production_key',recipe) IN (
       (2,'oteryn:item.tibia.i22767','oteryn:novelty-item.i22767.v1'),
       (9,'oteryn:item.tibia.i9392','oteryn:novelty-item.i9392.v1')),false))$shape$;
 FOR edit IN SELECT * FROM (VALUES
  ('game_item_consume_transform_admit()', 'OR (NEW.source_kind=2 AND i.definition_production_key=',
   $admit$OR (NEW.source_kind=2 AND i.quantity=1 AND EXISTS(SELECT 1 FROM game_character_equipment_slots e
          WHERE e.item_instance_id=i.item_instance_id AND e.character_id=NEW.character_id AND e.world_id=NEW.world_id
           AND e.slot=NEW.source_ordinal AND to_jsonb(e)=NEW.source_location
           AND (e.slot,i.definition_production_key) IN ((2,'oteryn:item.tibia.i22767'),(9,'oteryn:item.tibia.i9392'))))
       OR (NEW.source_kind=2 AND i.definition_production_key=$admit$),
  ('game_item_consume_transform_complete(uuid)', 'e.world_id=r.world_id AND e.slot=1)',
   $complete$e.world_id=r.world_id AND (e.slot=1 OR (e.slot=r.source_ordinal AND (e.slot,i.definition_production_key)
           IN ((2,'oteryn:item.tibia.i22767'),(9,'oteryn:item.tibia.i9392')))))$complete$)
 ) changes(signature,anchor,replacement) LOOP
   body:=pg_get_functiondef(edit.signature::regprocedure);
   IF (length(body)-length(replace(body,edit.anchor,'')))/length(edit.anchor)<>1 THEN
     RAISE EXCEPTION 'worn item guard layout changed in %',edit.signature;
   END IF;
   EXECUTE replace(body,edit.anchor,edit.replacement);
 END LOOP;
END $migration$;

-- The latest use of one cooldown key of one Character.
CREATE INDEX game_item_action_personal_cooldown ON game_item_consume_transform_records(
 character_id,(effects->'personal'->'cooldown'->>'key'),receipt_sequence DESC)
 WHERE effects->'personal'->'cooldown'->>'key' IS NOT NULL;
