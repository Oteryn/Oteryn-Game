-- The Ugly Monster loses an item now and then when it is hurt (Crystal
-- creaturescripts_ugly_monster.lua, onHealthChange). One more copied creature event of
-- migration 1423 with its own rule, source file and closed item list. Every accepted cause and
-- every guard of that migration stays as it is.
DO $$
DECLARE body TEXT; amended TEXT; anchor TEXT;
BEGIN
 body:=pg_get_functiondef('game_w01_death_ground_shape(game_spell_item_receipts)'::regprocedure);
 anchor:='AND ((r.creature_definition_key=''oteryn:creature.minion_of_gaz_haragoth''';
 IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
  RAISE EXCEPTION 'W01 creature event shape changed before the Ugly Monster';
 END IF;
 amended:=replace(body,anchor,$a$AND ((r.creature_definition_key='oteryn:creature.ugly_monster'
    AND r.creature_source_body_digest=decode('3d0ff9b7a892cde2b5dfaad70dd383ead76dd622d81fae60dd5f3d9635480286','hex')
    AND convert_from(r.intent,'UTF8')::jsonb->'source_event'->>'rule'='w01.ugly-monster.drop'
    AND convert_from(r.intent,'UTF8')::jsonb->'source_event'->'action_id'='null'::jsonb)
   OR (r.creature_definition_key='oteryn:creature.minion_of_gaz_haragoth'$a$);
 EXECUTE amended;

 body:=pg_get_functiondef('game_w01_death_ground_proven()'::regprocedure);
 anchor:='NEW.operation_count NOT BETWEEN 0 AND 1';
 IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
  RAISE EXCEPTION 'W01 creature event count proof changed before the Ugly Monster';
 END IF;
 amended:=replace(body,anchor,anchor||$a$
  OR (rule='w01.ugly-monster.drop' AND NEW.operation_count<>1)$a$);
 anchor:='OR (rule=''w01.corrupted-soul.transform'' AND';
 IF (length(amended)-length(replace(amended,anchor,'')))/length(anchor)<>1 THEN
  RAISE EXCEPTION 'W01 creature event line proof changed before the Ugly Monster';
 END IF;
 amended:=replace(amended,anchor,$a$OR (rule='w01.ugly-monster.drop' AND
    (l.operation_kind<>1 OR l.quantity_before<>0 OR l.quantity_after<>1 OR op->>'kind' IS DISTINCT FROM 'mint_ground'
     OR op->'quantity' IS DISTINCT FROM '1'::jsonb OR op->'lifetime' IS DISTINCT FROM 'null'::jsonb
     OR op->'decay_chain' IS DISTINCT FROM '[]'::jsonb
     OR l.definition_production_key NOT IN('oteryn:item.tibia.i836','oteryn:item.tibia.i3577','oteryn:item.tibia.i3582',
      'oteryn:item.tibia.i3586','oteryn:item.tibia.i3587','oteryn:item.tibia.i3591','oteryn:item.tibia.i3593',
      'oteryn:item.tibia.i3601','oteryn:item.tibia.i30059','oteryn:item.tibia.i30060','oteryn:item.tibia.i30061')))
   $a$||anchor);
 EXECUTE amended;
END $$;
