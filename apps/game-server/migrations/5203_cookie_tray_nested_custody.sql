-- Lump of cake dough on an ordinary cookie tray may use either operand from a nested
-- container. The filled tray takes the exact place of a nested empty tray.
-- Custody, debit and completion keep the nested proofs of 0881 and 3260.
DO $migration$
DECLARE previous TEXT; body TEXT; anchor TEXT; arm TEXT;
BEGIN
    SELECT pg_get_expr(conbin,conrelid) INTO STRICT previous FROM pg_constraint
     WHERE conrelid='game_item_craft_records'::regclass
       AND conname='game_item_craft_ingredient_location_check';
    ALTER TABLE game_item_craft_records DROP CONSTRAINT game_item_craft_ingredient_location_check;
    EXECUTE format($check$
        ALTER TABLE game_item_craft_records ADD CONSTRAINT game_item_craft_ingredient_location_check
        CHECK ((%s) OR (
            recipe='oteryn:item-conversion.fill-cookie-tray' AND ingredient_item_instance_id IS NOT NULL
            AND jsonb_typeof(ingredient_location) IS NOT DISTINCT FROM 'object'
            AND octet_length(ingredient_location::text) BETWEEN 2 AND 4096
            AND ingredient_location ?& ARRAY['item_instance_id','parent_item_instance_id',
                'world_id','placement_ordinal','placed_transaction_id']
        ))$check$, previous);

    SELECT pg_get_expr(conbin,conrelid) INTO STRICT previous FROM pg_constraint
     WHERE conrelid='game_item_craft_records'::regclass
       AND conname='game_item_craft_event_source_location_check';
    ALTER TABLE game_item_craft_records DROP CONSTRAINT game_item_craft_event_source_location_check;
    EXECUTE format($check$
        ALTER TABLE game_item_craft_records ADD CONSTRAINT game_item_craft_event_source_location_check
        CHECK ((%s) OR (
            recipe='oteryn:item-conversion.fill-cookie-tray' AND consume_source
            AND ingredient_item_instance_id IS NOT NULL
            AND before_item->>'definition_production_key' IS NOT DISTINCT FROM 'oteryn:item.tibia.i6276'
            AND jsonb_typeof(event_source_location) IS NOT DISTINCT FROM 'object'
            AND octet_length(event_source_location::text) BETWEEN 2 AND 4096
            AND event_source_location ?& ARRAY['item_instance_id','parent_item_instance_id',
                'world_id','placement_ordinal','placed_transaction_id']
        ))$check$, previous);

    body:=pg_get_functiondef('game_item_craft_admit()'::regprocedure);
    anchor:='SELECT * INTO i FROM game_item_instances WHERE item_instance_id=NEW.source_item_instance_id FOR UPDATE;';
    arm:=$arm$
    IF NEW.recipe='oteryn:item-conversion.fill-cookie-tray' AND (
        NEW.consume_source IS NOT TRUE
        OR NEW.before_item->>'definition_production_key' IS DISTINCT FROM 'oteryn:item.tibia.i6276'
        OR NEW.before_item->>'definition_revision_ref' IS DISTINCT FROM 'definition-r1'
        OR NEW.ingredient_before_item->>'definition_production_key' IS DISTINCT FROM 'oteryn:item.tibia.i3464'
        OR NEW.ingredient_before_item->>'definition_revision_ref' IS DISTINCT FROM 'definition-r1'
        OR NEW.ingredient_before_item->>'quantity' IS DISTINCT FROM '1'
        OR NEW.ingredient_count IS DISTINCT FROM 1
        OR jsonb_array_length(NEW.outputs)<>1
        OR NEW.outputs->0->>'key' IS DISTINCT FROM 'oteryn:item.tibia.i8020'
        OR NEW.outputs->0->>'revision' IS DISTINCT FROM 'definition-r1'
        OR NEW.outputs->0->>'count' IS DISTINCT FROM '1'
        OR NEW.outputs->0 ?| ARRAY['ground','stack_before','merge_before']
        OR NEW.outputs->0->>'nested_parent'
            IS DISTINCT FROM NEW.ingredient_location->>'parent_item_instance_id'
        OR (NEW.ingredient_location IS NOT NULL AND (NEW.outputs->0->>'ordinal')::numeric
            IS DISTINCT FROM (NEW.ingredient_location->>'placement_ordinal')::numeric)
    ) THEN RAISE EXCEPTION 'unqualified cookie tray fill' USING ERRCODE='23514'; END IF;
$arm$;
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
        RAISE EXCEPTION 'expected one craft input lock';
    END IF;
    body:=replace(body,anchor,anchor||arm);
    -- The arm above binds the filled tray to the place the empty one leaves.
    anchor:=$arm$IF o ? 'nested_parent' AND (
         o ? 'ground' OR$arm$;
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
        RAISE EXCEPTION 'expected one nested craft output guard';
    END IF;
    EXECUTE replace(body,anchor,$arm$IF o ? 'nested_parent' AND NEW.recipe<>'oteryn:item-conversion.fill-cookie-tray' AND (
         o ? 'ground' OR$arm$);
END $migration$;
