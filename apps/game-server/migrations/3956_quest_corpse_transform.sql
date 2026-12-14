-- The Quest transaction binds the selected ground instance and the selected
-- carried tool to the same immutable occurrence as its weighted outcome.
CREATE TABLE game_quest_corpse_transforms (
    transaction_id UUID PRIMARY KEY CHECK(game_character_is_uuid_v7(transaction_id)),
    character_id UUID NOT NULL,
    cause_id UUID NOT NULL,
    cause_ordinal NUMERIC(20,0) NOT NULL,
    transition_key TEXT NOT NULL,
    corpse_item UUID NOT NULL UNIQUE REFERENCES game_item_instances,
    item_instance_id UUID NOT NULL REFERENCES game_item_instances,
    before_item JSONB NOT NULL,
    before_ground JSONB NOT NULL,
    replacement TEXT NOT NULL,
    replacement_revision TEXT NOT NULL,
    percentile SMALLINT NOT NULL CHECK(percentile BETWEEN 0 AND 99),
    actor_position JSONB NOT NULL,
    proof BYTEA NOT NULL CHECK(octet_length(proof) BETWEEN 1 AND 16384),
    created_xact_id XID8 NOT NULL DEFAULT pg_current_xact_id(),
    UNIQUE(character_id,cause_id,cause_ordinal,transition_key),
    FOREIGN KEY(character_id,cause_id,cause_ordinal,transition_key)
        REFERENCES game_quest_reward_sources(character_id,cause_id,cause_ordinal,transition_key)
        DEFERRABLE INITIALLY DEFERRED,
    CHECK(corpse_item<>item_instance_id)
);
CREATE INDEX game_quest_corpse_transform_tool ON game_quest_corpse_transforms(item_instance_id);
CREATE TRIGGER game_quest_corpse_transform_immutable BEFORE UPDATE OR DELETE ON game_quest_corpse_transforms
    FOR EACH ROW EXECUTE FUNCTION game_item_immutable();
CREATE TRIGGER game_quest_corpse_transform_no_truncate BEFORE TRUNCATE ON game_quest_corpse_transforms
    EXECUTE FUNCTION game_item_reject_truncate();

CREATE FUNCTION game_quest_corpse_transform_proven(old_item JSONB, new_item JSONB)
RETURNS BOOLEAN LANGUAGE SQL STABLE AS $$
    SELECT EXISTS (
        SELECT 1 FROM game_quest_corpse_transforms t
        WHERE t.transaction_id=(new_item->>'last_transaction_id')::uuid
          AND t.corpse_item=(new_item->>'item_instance_id')::uuid
          AND t.created_xact_id=pg_current_xact_id() AND t.before_item=old_item
          AND old_item->>'lifecycle'='1' AND old_item->>'quantity'='1'
          AND new_item->>'definition_production_key'=t.replacement
          AND new_item->>'definition_revision_ref'=t.replacement_revision
          AND (new_item->>'state_revision')::numeric=(old_item->>'state_revision')::numeric+1
          AND new_item-ARRAY['definition_production_key','definition_revision_ref','state_revision','last_transaction_id']
              =old_item-ARRAY['definition_production_key','definition_revision_ref','state_revision','last_transaction_id']
    )
$$;

CREATE FUNCTION game_quest_corpse_transform_complete() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE source_plan JSONB; t game_quest_corpse_transforms%ROWTYPE; selected JSONB; ingress JSONB; source_bytes JSONB;
BEGIN
    IF TG_TABLE_NAME='game_quest_reward_sources' THEN
        IF NEW.plan #> '{corpse_target,transform}' IS NULL THEN RETURN NULL; END IF;
        source_plan:=NEW.plan;
        SELECT * INTO STRICT t FROM game_quest_corpse_transforms
        WHERE (character_id,cause_id,cause_ordinal,transition_key)
            =(NEW.character_id,NEW.cause_id,NEW.cause_ordinal,NEW.transition_key);
    ELSE
        t:=NEW;
        SELECT plan INTO STRICT source_plan FROM game_quest_reward_sources
        WHERE (character_id,cause_id,cause_ordinal,transition_key)
            =(t.character_id,t.cause_id,t.cause_ordinal,t.transition_key)
          AND created_xact_id=pg_current_xact_id();
    END IF;
    SELECT effect INTO selected FROM (
        SELECT value->'effect' AS effect,
            sum((value->>'chance')::int) OVER (ORDER BY ordinality) AS boundary
        FROM jsonb_array_elements(source_plan #> '{corpse_target,transform,outcomes}') WITH ORDINALITY
    ) bins WHERE t.percentile<boundary ORDER BY boundary LIMIT 1;
    ingress:=convert_from(t.proof,'UTF8')::jsonb #> '{carried_use,intent}';
    SELECT jsonb_agg(get_byte(uuid_send(t.item_instance_id),n) ORDER BY n)
        INTO source_bytes FROM generate_series(0,15) bytes(n);
    IF t.created_xact_id<>pg_current_xact_id() OR selected IS NULL
       OR convert_from(t.proof,'UTF8')::jsonb #> '{carried_use,source}' IS DISTINCT FROM source_bytes
       OR jsonb_typeof(ingress) IS DISTINCT FROM 'array'
       OR jsonb_array_length(ingress) NOT BETWEEN 1 AND 4096
       OR EXISTS(SELECT 1 FROM jsonb_array_elements(ingress) value
           WHERE CASE WHEN value::text ~ '^[0-9]{1,3}$' THEN value::text::integer NOT BETWEEN 0 AND 255 ELSE true END)
       OR coalesce(selected->'reward','null'::jsonb) IS DISTINCT FROM source_plan->'give'
       OR t.replacement IS DISTINCT FROM 'oteryn:item.tibia.i'||(source_plan #>> '{corpse_target,transform,replacement}')
       OR t.before_item->>'definition_production_key' IS DISTINCT FROM 'oteryn:item.tibia.i'||(source_plan #>> '{corpse_target,appearance}')
       OR NOT EXISTS (
          SELECT 1 FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id,world_id)
          JOIN game_corpse_source_races p USING(item_instance_id)
          JOIN game_item_mint_receipts m USING(item_instance_id)
          WHERE i.item_instance_id=t.corpse_item AND i.minted_transaction_id=p.mint_transaction_id
            AND m.transaction_id=p.mint_transaction_id AND m.loot_purpose_key='CORPSE_MATERIALIZATION'
            AND (p.race_key=source_plan->>'creature_target'
                OR coalesce(source_plan #> '{corpse_target,transform,alternate_races}','[]'::jsonb) ? p.race_key)
            AND floor(extract(epoch FROM transaction_timestamp())*1000)::bigint-m.occurred_at
                BETWEEN 0 AND (source_plan #>> '{corpse_target,maximum_age_ms}')::bigint-1
            AND to_jsonb(g)=t.before_ground AND game_quest_corpse_adjacent(g.spatial_position,t.actor_position)
            AND game_quest_corpse_transform_proven(t.before_item,to_jsonb(i)))
       OR NOT EXISTS (
           SELECT 1 FROM game_quest_callback_carried(t.character_id,(t.before_item->>'world_id')::uuid) carried
           JOIN game_item_instances i ON i.item_instance_id=carried.item
           WHERE carried.item=t.item_instance_id AND i.lifecycle=1 AND i.definition_family='Item'
             AND i.definition_production_key=source_plan->>'carried_item')
    THEN RAISE EXCEPTION 'quest corpse transform lacks exact custody and outcome proof' USING ERRCODE='23514'; END IF;
    RETURN NULL;
END $$;
CREATE CONSTRAINT TRIGGER game_quest_corpse_transform_complete AFTER INSERT ON game_quest_corpse_transforms
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_quest_corpse_transform_complete();
CREATE CONSTRAINT TRIGGER game_quest_reward_corpse_transform_complete AFTER INSERT ON game_quest_reward_sources
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_quest_corpse_transform_complete();

DO $migration$
DECLARE body TEXT; start_at INTEGER; guard TEXT; anchor TEXT;
BEGIN
    FOR guard IN SELECT unnest(ARRAY['game_item_instance_guard','game_item_instance_change_proven']) LOOP
        body:=pg_get_functiondef((guard || '()')::regprocedure);
        start_at:=regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
        IF start_at=0 THEN RAISE EXCEPTION 'missing item guard predecessor: %',guard; END IF;
        EXECUTE overlay(body placing E'BEGIN\n'||CASE guard
        WHEN 'game_item_instance_guard' THEN $guard$
            IF TG_OP='UPDATE' AND game_quest_corpse_transform_proven(
                to_jsonb(OLD),to_jsonb(NEW)||jsonb_build_object('state_revision',OLD.state_revision+1))
            THEN NEW.state_revision:=OLD.state_revision+1; RETURN NEW; END IF;
        $guard$ ELSE $guard$
            IF TG_OP='UPDATE' AND game_quest_corpse_transform_proven(to_jsonb(OLD),to_jsonb(NEW))
            THEN RETURN NULL; END IF;
        $guard$ END from start_at for 5);
    END LOOP;

    body:=pg_get_functiondef('game_quest_corpse_sample_complete()'::regprocedure);
    anchor:='IF NOT (source_row.plan ? ''corpse_target'') THEN';
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
        RAISE EXCEPTION 'missing corpse sample predecessor';
    END IF;
    EXECUTE replace(body,anchor,'IF NOT (source_row.plan ? ''corpse_target'') OR source_row.plan #> ''{corpse_target,transform}'' IS NOT NULL THEN');

    body:=pg_get_functiondef('game_quest_carried_use_complete()'::regprocedure);
    anchor:='IF NOT (NEW.plan ? ''carried_item'') THEN';
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
        RAISE EXCEPTION 'missing carried use predecessor';
    END IF;
    EXECUTE replace(body,anchor,'IF NOT (NEW.plan ? ''carried_item'') OR NEW.plan #> ''{corpse_target,transform}'' IS NOT NULL THEN');

    body:=pg_get_functiondef('game_quest_reward_mint_claim_key(uuid,uuid,numeric,text,jsonb)'::regprocedure);
    anchor:='OR v_plan->''per_occurrence_mint''=''true''::jsonb OR (';
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
        RAISE EXCEPTION 'missing reward occurrence predecessor';
    END IF;
    EXECUTE replace(body,anchor,'OR v_plan #> ''{corpse_target,transform}'' IS NOT NULL '||anchor);

    -- The original schedule remains authoritative. A quest transform advances
    -- the appearance immediately and proves the predecessor of the next timer.
    body:=pg_get_functiondef('game_spell_field_temporal_capture()'::regprocedure);
    anchor:='THEN RAISE EXCEPTION ''field stage requires exact preceding receipt''';
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
        RAISE EXCEPTION 'missing corpse decay predecessor';
    END IF;
    EXECUTE replace(body,anchor,$proof$
        AND NOT EXISTS (
            SELECT 1 FROM game_quest_corpse_transforms t
            JOIN game_spell_field_temporal_schedules previous
              ON previous.item_instance_id=t.corpse_item AND previous.source_stage=p.source_stage-1
                AND previous.source_transaction_id=p.source_transaction_id
                AND previous.source_ordinal=p.source_ordinal
            WHERE t.corpse_item=OLD.item_instance_id AND t.transaction_id=OLD.last_transaction_id
              AND p.source_transaction_id=OLD.minted_transaction_id
              AND (OLD.definition_family,OLD.definition_production_key,OLD.definition_revision_ref)
                 =('Item',t.replacement,t.replacement_revision)
              AND (previous.target_family,previous.target_production_key,previous.target_revision)
                 =('Item',t.replacement,t.replacement_revision)
              AND (previous.definition_family,previous.definition_production_key,previous.definition_revision)
                 =(t.before_item->>'definition_family',t.before_item->>'definition_production_key',
                   t.before_item->>'definition_revision_ref')
              AND OLD.state_revision=(t.before_item->>'state_revision')::numeric+1
        ) THEN RAISE EXCEPTION 'field stage requires exact preceding receipt'$proof$);

    -- Crystal 201189f items.xml:23650-23670. Retain the Worker Golem's native timers.
    body:=pg_get_functiondef('game_summer_corpse_chain(text)'::regprocedure);
    anchor:='WHEN ''oteryn:item.tibia.i54678'' THEN';
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
        RAISE EXCEPTION 'missing golem corpse chain anchor';
    END IF;
    EXECUTE replace(body,anchor,'WHEN ''oteryn:item.tibia.i8887'' THEN ARRAY[8887,8888,8889,8890] '||anchor);
    IF game_source_corpse_durations_v1('oteryn:item.tibia.i8887')
        IS DISTINCT FROM ARRAY[10000,300000,300000,60000]::BIGINT[] THEN
        RAISE EXCEPTION 'golem corpse durations differ from the retained Item facts';
    END IF;

    EXECUTE format('ALTER FUNCTION game_quest_corpse_transform_proven(JSONB,JSONB) SET search_path=pg_catalog,%I,pg_temp',current_schema());
    EXECUTE format('ALTER FUNCTION game_quest_corpse_transform_complete() SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $migration$;

REVOKE ALL ON game_quest_corpse_transforms FROM PUBLIC;
GRANT SELECT,INSERT ON game_quest_corpse_transforms TO oteryn_game_runtime;
GRANT SELECT ON game_quest_corpse_transforms TO oteryn_game_control;
REVOKE ALL ON FUNCTION game_quest_corpse_transform_proven(JSONB,JSONB),game_quest_corpse_transform_complete() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_quest_corpse_transform_proven(JSONB,JSONB) TO oteryn_game_runtime;
