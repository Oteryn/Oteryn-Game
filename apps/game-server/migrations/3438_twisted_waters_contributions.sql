-- WCONTRIB: personal Shimmer Swimmer restriction joins the existing craft receipt.
CREATE TABLE game_twisted_water_catches (
    character_id UUID PRIMARY KEY REFERENCES game_character_roots(character_id),
    world_id UUID NOT NULL,
    last_catch_at BIGINT NOT NULL,
    transaction_id UUID NOT NULL REFERENCES game_item_craft_records(transaction_id)
);
CREATE INDEX game_twisted_water_catches_transaction ON game_twisted_water_catches(transaction_id);
REVOKE ALL ON game_twisted_water_catches FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_twisted_water_catches TO oteryn_game_runtime;
GRANT SELECT ON game_twisted_water_catches TO oteryn_game_control;

CREATE FUNCTION game_twisted_water_catch_admit() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP='UPDATE' AND (
        NEW.character_id<>OLD.character_id
        OR NEW.last_catch_at::numeric<OLD.last_catch_at::numeric+72000000
    ) THEN RAISE EXCEPTION 'Shimmer Swimmer requires twenty elapsed hours' USING ERRCODE='23514'; END IF;
    IF NEW.last_catch_at < floor(extract(epoch FROM transaction_timestamp())*1000)::bigint
        OR NEW.last_catch_at > ceil(extract(epoch FROM clock_timestamp())*1000)::bigint
        OR NOT EXISTS (
            SELECT 1 FROM game_item_craft_records r
            WHERE r.transaction_id=NEW.transaction_id AND r.created_xact_id=pg_current_xact_id()
                AND r.character_id=NEW.character_id AND r.world_id=NEW.world_id
                AND r.recipe='oteryn:gathering.crystal' AND r.consume_source
                AND EXISTS (
                    SELECT 1 FROM jsonb_array_elements(r.outputs) o
                    JOIN game_item_instances i ON i.item_instance_id=(o->>'item')::uuid
                    WHERE o->>'key'='oteryn:item.tibia.i12557' AND (o->>'count')::bigint=1
                        AND i.world_id=r.world_id AND i.lifecycle=1 AND i.quantity=1
                        AND i.definition_production_key='oteryn:item.tibia.i12557'
                        AND i.minted_transaction_id=r.transaction_id
                )
        ) THEN RAISE EXCEPTION 'Shimmer Swimmer cooldown requires current craft receipt and mint' USING ERRCODE='23514'; END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION game_twisted_water_catch_admit() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_twisted_water_catch_admit() TO oteryn_game_runtime;
CREATE TRIGGER game_twisted_water_catch_admission BEFORE INSERT OR UPDATE
 ON game_twisted_water_catches FOR EACH ROW EXECUTE FUNCTION game_twisted_water_catch_admit();

-- Reuse the World contribution owner and retain every previous craft envelope shape.
ALTER TABLE game_world_change_tallies DROP CONSTRAINT game_world_change_tallies_resource_check;
ALTER TABLE game_world_change_tallies ADD CHECK (resource IN ('coal','corpses','medicine','votes'));
ALTER TABLE game_world_change_contributions DROP CONSTRAINT game_world_change_contributions_resource_check;
ALTER TABLE game_world_change_contributions ADD CHECK (resource IN ('coal','corpses','medicine','votes'));

DO $migration$
DECLARE previous TEXT;
BEGIN
    SELECT pg_get_expr(conbin, conrelid) INTO STRICT previous FROM pg_constraint
     WHERE conrelid='game_item_craft_records'::regclass AND conname='game_item_craft_records_outputs_check';
    ALTER TABLE game_item_craft_records DROP CONSTRAINT game_item_craft_records_outputs_check;
    EXECUTE format($check$
        ALTER TABLE game_item_craft_records ADD CONSTRAINT game_item_craft_records_outputs_check
        CHECK ((%s) OR (consume_source AND jsonb_typeof(outputs)='array'
            AND jsonb_array_length(outputs)=0
            AND ((recipe='oteryn:gathering.crystal' AND before_item->>'definition_production_key'='oteryn:item.tibia.i3492')
                OR (recipe='oteryn:world-contribution.corpses' AND before_item->>'definition_production_key'='oteryn:item.tibia.i4178'))))
    $check$, previous);
END $migration$;

DO $migration$
DECLARE body TEXT; begin_at INT; arm TEXT;
BEGIN
    body := pg_get_functiondef('game_item_craft_admit()'::regprocedure);
    begin_at := regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
    IF begin_at=0 THEN RAISE EXCEPTION 'unexpected craft admission body'; END IF;
    arm := $arm$
    IF NEW.consume_source AND NEW.recipe='oteryn:gathering.crystal'
        AND jsonb_array_length(NEW.outputs)=0 AND NOT EXISTS (
            SELECT 1 FROM game_terrain_tool_receipts r
            WHERE r.game_session_id=NEW.game_session_id AND r.command_id=NEW.command_id
                AND r.character_id=NEW.character_id AND r.world_id=NEW.world_id
                AND r.intent=NEW.intent AND r.transformed_item_id IN (12558,12559,12560)
        ) THEN RAISE EXCEPTION 'empty fishing yield requires dirty-water terrain receipt' USING ERRCODE='23514'; END IF;
$arm$;
    EXECUTE overlay(body placing E'BEGIN\n'||arm from begin_at for 5);
END $migration$;

-- Exact Swamp Troll source chain, including its 60-second portable terminal body.
-- The existing temporal owner handles expiration after the corpse leaves Ground.
DO $migration$
DECLARE body TEXT; anchor TEXT;
BEGIN
    body := pg_get_functiondef('game_summer_corpse_chain(text)'::regprocedure);
    anchor := 'WHEN ''oteryn:item.tibia.i54678'' THEN';
    IF strpos(body, anchor)=0 THEN RAISE EXCEPTION 'corpse chain registry layout changed'; END IF;
    EXECUTE replace(body, anchor, 'WHEN ''oteryn:item.tibia.i6018'' THEN ARRAY[6018,4176,4177,4178] '||anchor);

    body := pg_get_functiondef('game_summer_corpse_schedule()'::regprocedure);
    anchor := 'FOR stage IN 1..array_length(chain,1)-1 LOOP';
    IF strpos(body, anchor)=0 THEN RAISE EXCEPTION 'corpse schedule layout changed'; END IF;
    body := replace(body, anchor, 'FOR stage IN 1..(array_length(chain,1)-CASE WHEN chain[1]=6018 THEN 0 ELSE 1 END) LOOP');
    anchor := '''Item'',''oteryn:item.tibia.i''||chain[stage+1]::text,''definition-r1''';
    IF strpos(body, anchor)=0 THEN RAISE EXCEPTION 'corpse schedule target layout changed'; END IF;
    EXECUTE replace(body, anchor, 'CASE WHEN chain[stage+1] IS NOT NULL THEN ''Item'' END,''oteryn:item.tibia.i''||chain[stage+1]::text,CASE WHEN chain[stage+1] IS NOT NULL THEN ''definition-r1'' END');

    body := pg_get_functiondef('game_spell_field_temporal_schedule_proven()'::regprocedure);
    anchor := 'NEW.source_stage NOT BETWEEN 1 AND array_length(chain,1)-1';
    IF strpos(body, anchor)=0 THEN RAISE EXCEPTION 'corpse temporal proof stage layout changed'; END IF;
    body := replace(body, anchor, 'NEW.source_stage NOT BETWEEN 1 AND (array_length(chain,1)-CASE WHEN chain[1]=6018 THEN 0 ELSE 1 END)');
    anchor := 'NEW.target_family IS DISTINCT FROM ''Item'' OR NEW.target_revision IS DISTINCT FROM ''definition-r1''';
    IF strpos(body, anchor)=0 THEN RAISE EXCEPTION 'corpse temporal proof target layout changed'; END IF;
    EXECUTE replace(body, anchor, 'NEW.target_family IS DISTINCT FROM (CASE WHEN chain[NEW.source_stage+1] IS NOT NULL THEN ''Item'' END) OR NEW.target_revision IS DISTINCT FROM (CASE WHEN chain[NEW.source_stage+1] IS NOT NULL THEN ''definition-r1'' END)');
END $migration$;

CREATE FUNCTION game_twisted_waters_portable_corpse(p_item UUID) RETURNS BOOLEAN
LANGUAGE sql STABLE STRICT AS $$
    SELECT EXISTS (
        SELECT 1 FROM game_item_instances i
        JOIN game_item_mint_receipts m ON m.item_instance_id=i.item_instance_id
            AND m.transaction_id=i.minted_transaction_id
        JOIN game_spell_field_temporal_schedules s ON s.item_instance_id=i.item_instance_id
            AND s.source_transaction_id=m.transaction_id AND s.source_ordinal=0 AND s.source_stage=4
        WHERE i.item_instance_id=p_item AND i.lifecycle=1 AND i.quantity=1
          AND i.definition_family='Item' AND i.definition_production_key='oteryn:item.tibia.i4178'
          AND i.definition_revision_ref='definition-r1'
          AND m.loot_purpose_key='CORPSE_MATERIALIZATION' AND m.draw_ordinal=0
          AND m.loot_table_production_key='oteryn:item.tibia.i6018'
          AND s.definition_production_key=i.definition_production_key AND s.target_production_key IS NULL
    )
$$;
REVOKE ALL ON FUNCTION game_twisted_waters_portable_corpse(UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_twisted_waters_portable_corpse(UUID) TO oteryn_game_runtime;

DO $migration$
DECLARE body TEXT; anchor TEXT;
BEGIN
    body := pg_get_functiondef('game_item_plain_corpse_source(uuid)'::regprocedure);
    anchor := 'SELECT EXISTS(SELECT 1 FROM game_item_mint_receipts';
    IF strpos(body, anchor)=0 THEN RAISE EXCEPTION 'plain corpse provenance layout changed'; END IF;
    EXECUTE replace(body, anchor, $proof$
        SELECT (game_twisted_waters_portable_corpse(p_item) AND EXISTS(
            SELECT 1 FROM game_item_ground_locations g
            JOIN game_item_mint_receipts m ON m.item_instance_id=g.item_instance_id
            WHERE g.item_instance_id=p_item AND m.loot_purpose_key='CORPSE_MATERIALIZATION'
              AND g.world_id=m.death_world_id AND g.scope_kind=m.death_scope_kind
              AND g.channel_id IS NOT DISTINCT FROM m.death_channel_id
              AND g.instance_id IS NOT DISTINCT FROM m.death_instance_id
              AND g.runtime_scope_ownership_generation=m.death_scope_ownership_generation
              AND game_corpse_retirement_deadline(p_item)>floor(extract(epoch FROM statement_timestamp())*1000)::bigint
              AND NOT EXISTS(SELECT 1 FROM game_item_corpse_container_entries WHERE parent_item_instance_id=p_item)
        )) OR EXISTS(SELECT 1 FROM game_item_mint_receipts
    $proof$);

    body := pg_get_functiondef('game_item_general_decay_chain(uuid)'::regprocedure);
    anchor := 'SELECT EXISTS(SELECT 1 FROM game_spell_field_temporal_schedules';
    IF strpos(body, anchor)=0 THEN RAISE EXCEPTION 'portable corpse temporal provenance layout changed'; END IF;
    EXECUTE replace(body, anchor, 'SELECT game_twisted_waters_portable_corpse(p_item) OR EXISTS(SELECT 1 FROM game_spell_field_temporal_schedules');
    EXECUTE format('ALTER FUNCTION game_twisted_waters_portable_corpse(uuid) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $migration$;

-- A World corpse credit must reference the exact same-transaction custody debit.
CREATE FUNCTION game_twisted_waters_debit_proven() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.amount<>1 OR NOT EXISTS (
        SELECT 1 FROM game_item_craft_records c
        WHERE c.transaction_id=encode(NEW.operation_id,'hex')::uuid
          AND c.world_id=NEW.world_id AND c.created_xact_id=pg_current_xact_id()
          AND c.recipe='oteryn:world-contribution.corpses' AND c.consume_source
          AND c.before_item->>'definition_production_key'='oteryn:item.tibia.i4178'
          AND c.outputs='[]'::jsonb
    ) THEN
        RAISE EXCEPTION 'corpse contribution requires a matching custody debit' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_twisted_waters_debit_proven() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_twisted_waters_debit_proven() TO oteryn_game_runtime;
CREATE CONSTRAINT TRIGGER game_twisted_waters_debit_proven
    AFTER INSERT ON game_world_change_contributions DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW WHEN (NEW.resource='corpses') EXECUTE FUNCTION game_twisted_waters_debit_proven();
