-- Successful native pair operations mint one Exaltation Chest and move their
-- surviving operands into it. The original item, fee, dust and audit checks
-- remain in charge of the same fenced physical transaction.
-- The Forge proofs are patched in place, so 3890/3891/3892 predicates stay intact.
-- CREATE OR REPLACE through EXECUTE retains ownership and grants.

-- Timed owners retain custody of a pending instance until their own settlement.
-- Completed decay history is immutable and leaves the instance eligible.
CREATE OR REPLACE FUNCTION game_forge_pending_item_timer(p_item UUID) RETURNS boolean
LANGUAGE sql STABLE SET search_path FROM CURRENT AS $$
 SELECT EXISTS(SELECT 1 FROM game_item_timed_states t WHERE t.item_instance_id=p_item
    AND num_nonnulls(t.charges,t.remaining_ms,t.deadline_at)>0)
  OR EXISTS(SELECT 1 FROM game_spell_item_temporal_schedules t JOIN game_item_instances i USING(item_instance_id)
    WHERE t.item_instance_id=p_item
    AND (t.definition_family,t.definition_production_key,t.definition_revision) =
        (i.definition_family,i.definition_production_key,i.definition_revision_ref)
    AND NOT EXISTS(SELECT 1 FROM game_spell_item_temporal_receipts r WHERE r.item_instance_id=t.item_instance_id))
  OR EXISTS(SELECT 1 FROM game_spell_field_temporal_schedules t JOIN game_item_instances i USING(item_instance_id)
    WHERE t.item_instance_id=p_item
    AND (t.definition_family,t.definition_production_key,t.definition_revision) =
        (i.definition_family,i.definition_production_key,i.definition_revision_ref)
    AND NOT EXISTS(SELECT 1 FROM game_spell_field_temporal_receipts r
        WHERE r.item_instance_id=t.item_instance_id AND r.source_stage=t.source_stage))
$$;
REVOKE ALL ON FUNCTION game_forge_pending_item_timer(uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_forge_pending_item_timer(uuid) TO oteryn_game_runtime, oteryn_game_control;

DO $migration$
DECLARE
    definition TEXT;
    patch RECORD;
    current_signature TEXT := '';
BEGIN
    FOR patch IN SELECT * FROM (VALUES
        (1, 'game_forge_operation_admit()',
         $old$IF NEW.operation BETWEEN 1 AND 4 AND NEW.outputs<>'[]'::jsonb THEN
  RAISE EXCEPTION 'tier changes preserve ItemInstance identity' USING ERRCODE='23514'; END IF;$old$,
         $new$IF NEW.operation BETWEEN 1 AND 4 AND jsonb_array_length(NEW.outputs)<>
      (CASE WHEN NEW.reply->'succeeded'='true'::jsonb THEN 1 ELSE 0 END) THEN
  RAISE EXCEPTION 'successful Forge pair requires exactly one chest' USING ERRCODE='23514'; END IF;$new$),
        (2, 'game_forge_operation_admit()',
         $old$IF NEW.operation NOT IN(5,6) OR NOT game_character_is_uuid_v7$old$,
         $new$IF NEW.operation NOT BETWEEN 1 AND 6 OR NOT game_character_is_uuid_v7$new$),
        (3, 'game_forge_operation_admit()',
         $old$OR l->>'key'<>(CASE NEW.operation WHEN 5 THEN 'oteryn:item.tibia.i37109' ELSE 'oteryn:item.tibia.i37110' END)$old$,
         $new$OR l->>'key'<>(CASE WHEN NEW.operation BETWEEN 1 AND 4 THEN 'oteryn:item.tibia.i37561'
                        WHEN NEW.operation=5 THEN 'oteryn:item.tibia.i37109' ELSE 'oteryn:item.tibia.i37110' END)
    OR (NEW.operation BETWEEN 1 AND 4 AND l->>'revision'<>'definition-r1')$new$),
        (31, 'game_forge_operation_admit()',
         $old$  IF NEW.operation BETWEEN 1 AND 4 AND n<=2 THEN
   IF i.quantity<>1 OR$old$,
         $new$  IF NEW.operation BETWEEN 1 AND 4 AND n<=2 THEN
   IF game_forge_pending_item_timer(i.item_instance_id) THEN
    RAISE EXCEPTION 'Forge input is owned by an item timer' USING ERRCODE='23514'; END IF;
   IF i.quantity<>1 OR$new$),
        (4, 'game_forge_complete(uuid)',
         $old$expected_mints INT;$old$,
         $new$expected_mints INT; chest UUID; n INT; expected_location JSONB;$new$),
        (5, 'game_forge_complete(uuid)',
         $old$ FOR l IN SELECT value FROM jsonb_array_elements(p.inputs) LOOP$old$,
         $new$ chest:=(p.outputs->0->>'item')::uuid;
 IF p.operation BETWEEN 1 AND 4 AND p.reply->'succeeded'='true'::jsonb THEN
  IF jsonb_array_length(p.outputs)<>1 OR p.outputs->0->>'key' IS DISTINCT FROM 'oteryn:item.tibia.i37561'
     OR (SELECT count(*) FROM game_item_nested_entries WHERE parent_item_instance_id=chest)
        <>(SELECT count(*) FROM jsonb_array_elements(p.inputs) WITH ORDINALITY e(value,ord)
             WHERE ord<=2 AND (value->>'quantity_after')::bigint=1)
     OR EXISTS(SELECT 1 FROM game_item_container_entries WHERE parent_item_instance_id=chest)
     OR EXISTS(SELECT 1 FROM game_item_corpse_container_entries WHERE parent_item_instance_id=chest)
  THEN RAISE EXCEPTION 'Forge chest must contain exactly its surviving operands' USING ERRCODE='23514'; END IF;
 ELSE
  chest:=NULL;
 END IF;
 FOR l,n IN SELECT value,ord FROM jsonb_array_elements(p.inputs) WITH ORDINALITY e(value,ord) LOOP
  expected_location:=l->'location';
  IF chest IS NOT NULL AND n<=2 AND (l->>'quantity_after')::bigint=1 THEN
   expected_location:=jsonb_build_object('kind',2,'parent',chest,'ordinal',n);
   IF NOT EXISTS(SELECT 1 FROM game_item_nested_entries c WHERE c.item_instance_id=(l->>'item')::uuid
       AND c.parent_item_instance_id=chest AND c.placement_ordinal=n AND c.placed_transaction_id=p_transaction)
   THEN RAISE EXCEPTION 'Forge chest must receive the same surviving ItemInstance' USING ERRCODE='23514'; END IF;
  END IF;$new$),
        (6, 'game_forge_complete(uuid)',
         $old$game_forge_carried(p.character_id,r.world_id,i.item_instance_id,l->'location'))$old$,
         $new$game_forge_carried(p.character_id,r.world_id,i.item_instance_id,expected_location))$new$),
        -- Conversions keep their pre-consumption slot check. Crystal's Forge
        -- inserts the chest after removing the operands and resources.
        (7, 'game_forge_complete(uuid)',
         $old$jsonb_array_elements(p.inputs) c WHERE (c->>'quantity_after')::bigint=0$old$,
         $new$jsonb_array_elements(p.inputs) c WHERE chest IS NULL AND (c->>'quantity_after')::bigint=0$new$),
        (8, 'game_forge_transition_proven()',
         $old$WHERE NOT game_forge_admitted_material(l->>'key',l->>'revision'))$old$,
         $new$WHERE NOT game_forge_admitted_material(l->>'key',l->>'revision')
          AND NOT (p.operation BETWEEN 1 AND 4 AND p.reply->'succeeded'='true'::jsonb
            AND l->>'key'='oteryn:item.tibia.i37561' AND l->>'revision'='definition-r1'))$new$)
    ) AS updates(ordinal, signature, old_text, new_text) ORDER BY ordinal
    LOOP
        IF patch.signature <> current_signature THEN
            IF definition IS NOT NULL THEN
                EXECUTE definition;
            END IF;
            current_signature := patch.signature;
            definition := pg_get_functiondef(patch.signature::regprocedure);
        END IF;
        IF strpos(definition, patch.new_text) > 0 THEN
            CONTINUE;
        ELSIF strpos(definition, patch.old_text) > 0 THEN
            definition := replace(definition, patch.old_text, patch.new_text);
        ELSE
            RAISE EXCEPTION 'Forge chest patch % is missing its expected definition fragment', patch.ordinal;
        END IF;
    END LOOP;
    EXECUTE definition;
END;
$migration$;

-- The reverse custody guards admit only receipt-bound moves of the first two
-- inputs. The deferred Forge proof checks the exact destination and contents.
DO $migration$
DECLARE n TEXT; body TEXT; arm TEXT; begin_at INT;
BEGIN
 FOREACH n IN ARRAY ARRAY['game_item_container_entry_removal_proven','game_item_nested_entry_proven'] LOOP
  body:=pg_get_functiondef((n||'()')::regprocedure);
  IF position('forge_exaltation_chest_3967' IN body)>0 THEN CONTINUE; END IF;
  begin_at:=regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
  IF begin_at=0 THEN RAISE EXCEPTION 'unexpected existing proof body: %',n; END IF;
  arm:=$arm$
   -- forge_exaltation_chest_3967
   IF TG_OP='DELETE' AND EXISTS(
      SELECT 1 FROM game_item_instances i JOIN game_forge_operations p ON p.transaction_id=i.last_transaction_id
      CROSS JOIN LATERAL jsonb_array_elements(p.inputs) WITH ORDINALITY e(l,ord)
      WHERE i.item_instance_id=OLD.item_instance_id AND i.world_id=OLD.world_id
        AND p.created_xact_id=pg_current_xact_id() AND p.applied AND p.operation BETWEEN 1 AND 4
        AND p.reply->'succeeded'='true'::jsonb AND ord<=2
        AND (l->>'item')::uuid=OLD.item_instance_id AND (l->>'quantity_after')::bigint=1
        AND (l->'location'->>'kind')::int=$kind$
        AND (l->'location'->>'parent')::uuid=OLD.parent_item_instance_id
        AND (l->'location'->>'ordinal')::numeric=OLD.placement_ordinal$character$
   ) THEN RETURN NULL; END IF;
$arm$;
  IF n='game_item_container_entry_removal_proven' THEN
   arm:=replace(replace(arm,'$kind$','1'),'$character$',' AND p.character_id=OLD.character_id');
  ELSE
   arm:=replace(replace(arm,'$kind$','2'),'$character$','') || $arm$
   IF TG_OP='INSERT' AND EXISTS(
      SELECT 1 FROM game_forge_operations p
      CROSS JOIN LATERAL jsonb_array_elements(p.inputs) WITH ORDINALITY e(l,ord)
      WHERE p.transaction_id=NEW.placed_transaction_id AND p.created_xact_id=pg_current_xact_id()
        AND p.applied AND p.operation BETWEEN 1 AND 4 AND p.reply->'succeeded'='true'::jsonb
        AND ord<=2 AND (l->>'quantity_after')::bigint=1 AND (l->>'item')::uuid=NEW.item_instance_id
        AND (p.outputs->0->>'item')::uuid=NEW.parent_item_instance_id AND NEW.placement_ordinal=ord
   ) THEN PERFORM game_forge_complete(NEW.placed_transaction_id); RETURN NULL; END IF;
$arm$;
  END IF;
  EXECUTE overlay(body placing E'BEGIN\n'||arm from begin_at for 5);
 END LOOP;
END $migration$;
