-- Seasonal activation belongs to the same transaction as the server save.
CREATE TABLE game_world_seasonal_occurrences (
    world_id UUID NOT NULL,
    reset_epoch NUMERIC(20,0) NOT NULL,
    event_key TEXT NOT NULL CHECK (event_key IN (
        'kingsday', 'last_creep_standing', 'spring_into_life', 'tinder_box'
    )),
    occurrence_id BYTEA NOT NULL CHECK (octet_length(occurrence_id) = 32),
    PRIMARY KEY (world_id, reset_epoch, event_key),
    FOREIGN KEY (world_id, reset_epoch) REFERENCES game_world_event_epochs
);

CREATE TRIGGER game_world_seasonal_occurrences_immutable BEFORE UPDATE OR DELETE
    ON game_world_seasonal_occurrences FOR EACH ROW EXECUTE FUNCTION game_world_reset_history_immutable();

REVOKE ALL ON game_world_seasonal_occurrences FROM PUBLIC;
GRANT SELECT, INSERT ON game_world_seasonal_occurrences TO oteryn_game_runtime;
GRANT SELECT ON game_world_seasonal_occurrences TO oteryn_game_control;
-- Personal admission and credited-death state for the existing committed World days.
CREATE TABLE game_daily_variant_warpath (
    character_id UUID PRIMARY KEY REFERENCES game_character_roots(character_id),
    last_entry_attempt_ms BIGINT NOT NULL CHECK (last_entry_attempt_ms >= 0)
);

CREATE TABLE game_daily_variant_spider_progress (
    world_id UUID NOT NULL,
    reset_epoch NUMERIC(20,0) NOT NULL,
    character_id UUID NOT NULL REFERENCES game_character_roots(character_id),
    visits BIGINT NOT NULL DEFAULT 0 CHECK (visits >= 0),
    deaths SMALLINT NOT NULL DEFAULT 0 CHECK (deaths BETWEEN 0 AND 3),
    PRIMARY KEY (character_id, world_id, reset_epoch),
    FOREIGN KEY (world_id, reset_epoch) REFERENCES game_world_change_days(world_id, reset_epoch)
);

CREATE TABLE game_daily_variant_entries (
    game_session_id UUID NOT NULL,
    command_id NUMERIC(20,0) NOT NULL,
    character_id UUID NOT NULL REFERENCES game_character_roots(character_id),
    world_id UUID NOT NULL,
    reset_epoch NUMERIC(20,0) NOT NULL,
    source_hash BYTEA NOT NULL CHECK (octet_length(source_hash) = 32),
    admitted BOOLEAN NOT NULL,
    PRIMARY KEY (game_session_id, command_id),
    FOREIGN KEY (world_id, reset_epoch) REFERENCES game_world_change_days(world_id, reset_epoch)
);

CREATE TABLE game_daily_variant_spider_deaths (
    world_id UUID NOT NULL,
    reset_epoch NUMERIC(20,0) NOT NULL,
    occurrence BYTEA NOT NULL CHECK (octet_length(occurrence) = 52),
    character_id UUID NOT NULL REFERENCES game_character_roots(character_id),
    PRIMARY KEY (world_id, occurrence),
    FOREIGN KEY (world_id, reset_epoch) REFERENCES game_world_change_days(world_id, reset_epoch)
);

REVOKE ALL ON game_daily_variant_warpath, game_daily_variant_spider_progress,
    game_daily_variant_entries, game_daily_variant_spider_deaths FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_daily_variant_warpath,
    game_daily_variant_spider_progress TO oteryn_game_runtime;
GRANT SELECT, INSERT ON game_daily_variant_entries, game_daily_variant_spider_deaths TO oteryn_game_runtime;
GRANT SELECT ON game_daily_variant_warpath, game_daily_variant_spider_progress,
    game_daily_variant_entries, game_daily_variant_spider_deaths TO oteryn_game_control;
-- A carried tool that summons a temporary creature stays in the player's custody.
CREATE TABLE game_quest_carried_presence (
    character_id UUID NOT NULL,
    cause_id UUID NOT NULL,
    cause_ordinal NUMERIC(20,0) NOT NULL,
    transition_key TEXT NOT NULL,
    item_instance_id UUID NOT NULL REFERENCES game_item_instances(item_instance_id),
    before_item JSONB NOT NULL,
    before_location JSONB NOT NULL,
    location_kind TEXT NOT NULL CHECK(location_kind IN ('backpack','container','nested','equipment')),
    ingress BYTEA NOT NULL CHECK(octet_length(ingress) BETWEEN 1 AND 4096),
    created_xact_id XID8 NOT NULL DEFAULT pg_current_xact_id(),
    PRIMARY KEY(character_id,cause_id,cause_ordinal,transition_key),
    FOREIGN KEY(character_id,cause_id,cause_ordinal,transition_key)
        REFERENCES game_quest_reward_sources(character_id,cause_id,cause_ordinal,transition_key)
        DEFERRABLE INITIALLY DEFERRED
);
CREATE TRIGGER game_quest_carried_presence_immutable
    BEFORE UPDATE OR DELETE ON game_quest_carried_presence
    FOR EACH ROW EXECUTE FUNCTION game_item_immutable();
CREATE TRIGGER game_quest_carried_presence_no_truncate
    BEFORE TRUNCATE ON game_quest_carried_presence
    EXECUTE FUNCTION game_item_reject_truncate();
REVOKE ALL ON game_quest_carried_presence FROM PUBLIC;
GRANT SELECT,INSERT ON game_quest_carried_presence TO oteryn_game_runtime;
GRANT SELECT ON game_quest_carried_presence TO oteryn_game_control;

DO $migration$
DECLARE body TEXT; anchor TEXT := $anchor$    IF jsonb_typeof(NEW.plan->'take') IS DISTINCT FROM 'array'$anchor$;
BEGIN
    body := pg_get_functiondef('game_quest_carried_use_complete()'::regprocedure);
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
        RAISE EXCEPTION 'missing carried quest use guard';
    END IF;
    EXECUTE replace(body,anchor,$arm$    IF NEW.plan ? 'temporary_creature' THEN
        IF NEW.created_xact_id<>pg_current_xact_id()
            OR jsonb_typeof(NEW.plan->'temporary_creature') IS DISTINCT FROM 'object'
            OR NEW.plan->'take' IS DISTINCT FROM '[]'::jsonb
            OR NOT game_quest_carried_output_valid(NEW.plan)
            OR (SELECT count(*) FROM jsonb_array_elements(NEW.plan->'present') p
                WHERE p->>'item'=NEW.plan->>'carried_item' AND p->>'count'='1'
                    AND p->>'fluid_subtype' IS NULL)<>1
            OR NOT EXISTS (
                SELECT 1
                FROM game_quest_carried_presence p
                JOIN game_item_instances i USING(item_instance_id)
                CROSS JOIN LATERAL game_quest_callback_carried(p.character_id,i.world_id) c
                WHERE (p.character_id,p.cause_id,p.cause_ordinal,p.transition_key)
                    =(NEW.character_id,NEW.cause_id,NEW.cause_ordinal,NEW.transition_key)
                  AND p.created_xact_id=pg_current_xact_id()
                  AND i.lifecycle=1 AND i.quantity>=1 AND i.definition_family='Item'
                  AND i.definition_production_key=NEW.plan->>'carried_item'
                  AND p.before_item=to_jsonb(i) AND c.item=i.item_instance_id
                  AND (c.location,c.kind)=(p.before_location,p.location_kind)) THEN
            RAISE EXCEPTION 'non-consuming carried quest use lacks exact selected-instance proof'
                USING ERRCODE='23514';
        END IF;
        RETURN NULL;
    END IF;
$arm$ || anchor);
END $migration$;
-- The original move from the room's retained parchment is the removal occurrence.
-- Re-arm that placement two hours after the move, leaving every other MINT one-shot.
CREATE TABLE game_parchment_removals (
    mint_transaction_id UUID PRIMARY KEY REFERENCES game_map_item_mint_receipts(transaction_id),
    move_transaction_id UUID NOT NULL UNIQUE REFERENCES game_item_loop_move_receipts(transaction_id),
    reset_at TIMESTAMPTZ NOT NULL
);
CREATE TRIGGER game_parchment_removal_immutable
    BEFORE UPDATE OR DELETE ON game_parchment_removals
    FOR EACH ROW EXECUTE FUNCTION game_item_immutable();
CREATE TRIGGER game_parchment_removal_no_truncate
    BEFORE TRUNCATE ON game_parchment_removals
    EXECUTE FUNCTION game_item_reject_truncate();

ALTER TABLE game_map_item_mint_receipts ADD COLUMN parchment_previous UUID
    REFERENCES game_parchment_removals(mint_transaction_id)
    CHECK (parchment_previous IS NULL OR
           (placement_key=142006576221954 AND definition_production_key='oteryn:item.tibia.i2819'));
CREATE INDEX game_map_item_parchment_previous ON game_map_item_mint_receipts(parchment_previous)
    WHERE parchment_previous IS NOT NULL;
-- PostgreSQL truncates the generated name of the original five-column UNIQUE.
DO $migration$
DECLARE old_constraint TEXT;
BEGIN
    SELECT conname INTO STRICT old_constraint FROM pg_constraint
     WHERE conrelid='game_map_item_mint_receipts'::regclass AND contype='u'
       AND array_length(conkey,1)=5;
    EXECUTE format('ALTER TABLE game_map_item_mint_receipts DROP CONSTRAINT %I',old_constraint);
END $migration$;
CREATE UNIQUE INDEX game_map_item_mint_placement_cycle
    ON game_map_item_mint_receipts
    (world_id,channel_id,base_bundle_digest,reset_epoch,placement_key,parchment_previous)
    NULLS NOT DISTINCT;
CREATE UNIQUE INDEX game_parchment_mint_latest
    ON game_map_item_mint_receipts
    (world_id,channel_id,base_bundle_digest,reset_epoch,committed_at DESC,transaction_id DESC)
    WHERE placement_key=142006576221954 AND definition_production_key='oteryn:item.tibia.i2819';

CREATE FUNCTION game_parchment_mint_cycle() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE previous UUID; deadline TIMESTAMPTZ;
BEGIN
    NEW.parchment_previous := NULL;
    -- Native (33063,31624,-15), top-level ordinal 2, retains the parchment inscription.
    IF NEW.placement_key=142006576221954
        AND NEW.definition_production_key='oteryn:item.tibia.i2819' THEN
        SELECT m.transaction_id, r.reset_at INTO previous, deadline
          FROM game_map_item_mint_receipts m
          LEFT JOIN game_parchment_removals r ON r.mint_transaction_id=m.transaction_id
         WHERE (m.world_id,m.channel_id,m.base_bundle_digest,m.reset_epoch,m.placement_key)
             =(NEW.world_id,NEW.channel_id,NEW.base_bundle_digest,NEW.reset_epoch,NEW.placement_key)
         ORDER BY m.committed_at DESC,m.transaction_id DESC LIMIT 1;
        IF previous IS NOT NULL AND (deadline IS NULL OR deadline>statement_timestamp()) THEN
            RAISE EXCEPTION 'parchment seal has not reset' USING ERRCODE='23514';
        END IF;
        NEW.parchment_previous := previous;
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER game_parchment_mint_cycle BEFORE INSERT ON game_map_item_mint_receipts
    FOR EACH ROW WHEN (NEW.placement_key=142006576221954 AND NEW.definition_production_key='oteryn:item.tibia.i2819')
    EXECUTE FUNCTION game_parchment_mint_cycle();

CREATE FUNCTION game_parchment_removal() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
    IF NEW.from_kind=3 AND NEW.definition_family='Item'
       AND NEW.definition_production_key='oteryn:item.tibia.i2819' THEN
        INSERT INTO game_parchment_removals(mint_transaction_id,move_transaction_id,reset_at)
        SELECT m.transaction_id,r.transaction_id,statement_timestamp() + interval '2 hours'
        FROM game_map_item_mint_receipts m
        JOIN game_item_loop_move_receipts r ON r.transaction_id=NEW.transaction_id
        JOIN game_item_ground_locations g ON g.item_instance_id=m.item_instance_id
        WHERE m.item_instance_id=NEW.item_instance_id AND m.placement_key=142006576221954
          AND m.definition_production_key=NEW.definition_production_key
          AND (m.world_id,m.channel_id,m.spatial_position,m.map_revision)
              =(g.world_id,g.channel_id,g.spatial_position,g.map_revision)
          AND (r.world_id,r.channel_id,r.scope_generation)
              =(g.world_id,g.channel_id,g.runtime_scope_ownership_generation)
          AND r.created_xact_id=pg_current_xact_id()
          AND m.content_revision='sha256:'||encode(r.content_digest,'hex')
          AND game_world_reset_map_epoch_current(m.world_id,m.reset_epoch)
          AND NEW.to_spatial_position IS DISTINCT FROM m.spatial_position
        ON CONFLICT (mint_transaction_id) DO NOTHING;
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER game_parchment_removal AFTER INSERT ON game_item_loop_move_lines
    FOR EACH ROW WHEN (NEW.from_kind=3 AND NEW.definition_production_key='oteryn:item.tibia.i2819')
    EXECUTE FUNCTION game_parchment_removal();

DO $migration$
BEGIN
    EXECUTE format('ALTER FUNCTION game_parchment_mint_cycle() SET search_path=pg_catalog,%I,pg_temp',current_schema());
    EXECUTE format('ALTER FUNCTION game_parchment_removal() SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $migration$;
REVOKE ALL ON game_parchment_removals FROM PUBLIC;
REVOKE ALL ON FUNCTION game_parchment_mint_cycle(),game_parchment_removal() FROM PUBLIC;
GRANT SELECT ON game_parchment_removals TO oteryn_game_runtime;
GRANT SELECT ON game_parchment_removals TO oteryn_game_control;

-- Both AddItem offerings retire a newly dropped item in the physical move
-- transaction. Keep the existing retirement and audit proof for both sources.
ALTER TABLE game_dreamer_ring_offerings
    ALTER COLUMN trees_before DROP NOT NULL,
    ADD COLUMN basin_uid INTEGER,
    ADD COLUMN basin_recipient JSONB,
    ADD CHECK (
        (basin_uid IS NULL AND basin_recipient IS NULL AND trees_before IS NOT NULL)
        OR (basin_uid IS NOT NULL AND basin_uid BETWEEN 9033 AND 9040 AND trees_before IS NULL
            AND (basin_recipient IS NULL OR
                (jsonb_typeof(basin_recipient)='object' AND octet_length(basin_recipient::text)<=512)))
    );

DO $migration$
DECLARE body TEXT; old TEXT; replacement TEXT;
BEGIN
    body := pg_get_functiondef('game_dreamer_ring_admit()'::regprocedure);
    old := $old$AND i.lifecycle=1 AND i.quantity=1 AND i.definition_family='Item'
    AND i.definition_production_key='oteryn:item.tibia.i6299'$old$;
    replacement := $new$AND i.lifecycle=1 AND i.definition_family='Item'
    AND ((NEW.basin_uid IS NULL AND i.quantity=1 AND i.definition_production_key='oteryn:item.tibia.i6299')
         OR (NEW.basin_uid IS NOT NULL AND i.quantity BETWEEN 1 AND 100 AND i.definition_production_key='oteryn:item.tibia.i3042'
             AND g.spatial_position = CASE NEW.basin_uid
                WHEN 9033 THEN int4send(33098)||int4send(32816)||int2send(-13::smallint)
                WHEN 9034 THEN int4send(33293)||int4send(32741)||int2send(-13::smallint)
                WHEN 9035 THEN int4send(33073)||int4send(32589)||int2send(-13::smallint)
                WHEN 9036 THEN int4send(33240)||int4send(32855)||int2send(-13::smallint)
                WHEN 9037 THEN int4send(33276)||int4send(32552)||int2send(-14::smallint)
                WHEN 9038 THEN int4send(33233)||int4send(32692)||int2send(-13::smallint)
                WHEN 9039 THEN int4send(33135)||int4send(32682)||int2send(-12::smallint)
                WHEN 9040 THEN int4send(33161)||int4send(32831)||int2send(-10::smallint)
             END))$new$;
    IF (length(body)-length(replace(body,old,'')))/length(old)<>1 THEN
        RAISE EXCEPTION 'missing AddItem offering input guard';
    END IF;
    body := replace(body,old,replacement);
    old := 'AND l.to_kind=3 AND l.quantity_after=1';
    IF (length(body)-length(replace(body,old,'')))/length(old)<>1 THEN
        RAISE EXCEPTION 'missing AddItem move quantity guard';
    END IF;
    body := replace(body,old,'AND l.to_kind=3 AND l.quantity_after=i.quantity');
    old := 'AND i.last_transaction_id=r.transaction_id AND i.state_revision=l.state_revision_before+1)';
    IF (length(body)-length(replace(body,old,'')))/length(old)<>1 THEN
        RAISE EXCEPTION 'missing AddItem move lineage guard';
    END IF;
    body := replace(body,old,$new$AND
        ((i.last_transaction_id=r.transaction_id AND i.state_revision=l.state_revision_before+1)
         OR (NEW.basin_uid IS NOT NULL AND l.from_kind=0 AND i.minted_transaction_id=r.transaction_id
             AND i.last_transaction_id IS NULL AND i.state_revision=1)))$new$);
    EXECUTE body;
END $migration$;
-- The scope owner projects this durable intent into its local creature runtime.
CREATE TABLE game_parchment_wave_intents (
    move_transaction_id UUID PRIMARY KEY REFERENCES game_parchment_removals(move_transaction_id)
);
INSERT INTO game_parchment_wave_intents(move_transaction_id)
SELECT move_transaction_id FROM game_parchment_removals WHERE reset_at>statement_timestamp();
CREATE TRIGGER game_parchment_wave_intent_immutable
    BEFORE UPDATE OR DELETE ON game_parchment_wave_intents
    FOR EACH ROW EXECUTE FUNCTION game_item_immutable();
CREATE TRIGGER game_parchment_wave_intent_no_truncate
    BEFORE TRUNCATE ON game_parchment_wave_intents
    EXECUTE FUNCTION game_item_reject_truncate();
REVOKE ALL ON game_parchment_wave_intents FROM PUBLIC;
GRANT SELECT ON game_parchment_wave_intents TO oteryn_game_runtime,oteryn_game_control;

CREATE OR REPLACE FUNCTION game_parchment_removal() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
    IF NEW.from_kind=3 AND NEW.definition_family='Item'
       AND NEW.definition_production_key='oteryn:item.tibia.i2819' THEN
        WITH removed AS (
            INSERT INTO game_parchment_removals(mint_transaction_id,move_transaction_id,reset_at)
            SELECT m.transaction_id,r.transaction_id,statement_timestamp() + interval '2 hours'
            FROM game_map_item_mint_receipts m
            JOIN game_item_loop_move_receipts r ON r.transaction_id=NEW.transaction_id
            JOIN game_item_ground_locations g ON g.item_instance_id=m.item_instance_id
            JOIN game_item_instances i ON i.item_instance_id=m.item_instance_id
            JOIN game_runtime_scope_assignments a
              ON a.scope_key='\x01'::bytea||uuid_send(r.world_id)||uuid_send(r.channel_id)
            WHERE m.item_instance_id=NEW.item_instance_id AND m.placement_key=142006576221954
              AND (i.definition_family,i.definition_production_key,i.definition_revision_ref)
                  =(m.definition_family,m.definition_production_key,m.definition_revision_ref)
              AND (i.definition_family,i.definition_production_key,i.definition_revision_ref)
                  =(NEW.definition_family,NEW.definition_production_key,NEW.definition_revision_ref)
              AND i.minted_transaction_id=m.transaction_id AND i.last_transaction_id IS NULL
              AND i.lifecycle=1 AND i.quantity=m.quantity AND i.quantity=NEW.quantity_before
              AND i.state_revision=NEW.state_revision_before
              AND (m.world_id,m.channel_id,m.spatial_position,m.map_revision,m.content_revision)
                  =(g.world_id,g.channel_id,g.spatial_position,g.map_revision,g.content_revision)
              AND (r.world_id,r.channel_id)=(g.world_id,g.channel_id)
              AND g.corpse_ref=convert_to('map-item-materialization-v1','UTF8')
              AND m.runtime_scope_ownership_generation<=g.runtime_scope_ownership_generation
              AND g.runtime_scope_ownership_generation<=r.scope_generation
              AND a.state=1 AND a.ownership_generation=r.scope_generation
              AND r.created_xact_id=pg_current_xact_id()
              AND NEW.created_xact_id=pg_current_xact_id()
              AND m.content_revision='sha256:'||encode(r.content_digest,'hex')
              AND game_world_reset_map_epoch_current(m.world_id,m.reset_epoch)
              AND NEW.to_spatial_position IS DISTINCT FROM m.spatial_position
            ON CONFLICT (mint_transaction_id) DO NOTHING
            RETURNING move_transaction_id
        )
        INSERT INTO game_parchment_wave_intents(move_transaction_id)
        SELECT move_transaction_id FROM removed;
    END IF;
    RETURN NULL;
END $$;
DO $migration$
BEGIN
    EXECUTE format('ALTER FUNCTION game_parchment_removal() SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $migration$;
REVOKE ALL ON FUNCTION game_parchment_removal() FROM PUBLIC;

-- Commands expose their ordinal and session ID on the wire. Keep the draw root server-side.
CREATE TABLE game_receipt_random_root (
 singleton BOOLEAN PRIMARY KEY CHECK (singleton),
 secret BYTEA NOT NULL CHECK (octet_length(secret) = 32)
);
INSERT INTO game_receipt_random_root
 VALUES (TRUE, sha256(uuid_send(gen_random_uuid()) || uuid_send(gen_random_uuid())));
CREATE TRIGGER game_receipt_random_root_immutable BEFORE UPDATE OR DELETE
 ON game_receipt_random_root FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
CREATE TRIGGER game_receipt_random_root_no_truncate BEFORE TRUNCATE
 ON game_receipt_random_root EXECUTE FUNCTION game_character_reject_truncate();

REVOKE ALL ON game_receipt_random_root FROM PUBLIC;
GRANT SELECT ON game_receipt_random_root TO oteryn_game_runtime;
GRANT SELECT ON game_receipt_random_root TO oteryn_game_control;
DO $migration$
DECLARE definition TEXT; body TEXT; anchor TEXT; fn TEXT;
BEGIN
    SELECT pg_get_constraintdef(oid) INTO STRICT definition FROM pg_constraint
    WHERE conrelid='game_item_craft_records'::regclass AND conname='game_item_craft_records_outputs_check';

    ALTER TABLE game_item_craft_records DROP CONSTRAINT game_item_craft_records_outputs_check;
    EXECUTE 'ALTER TABLE game_item_craft_records ADD CONSTRAINT game_item_craft_records_outputs_check CHECK ('
        || substring(definition FROM 7) || $check$
        OR (recipe='oteryn:fishing.corpse' AND NOT consume_source
            AND jsonb_typeof(outputs)='array' AND jsonb_array_length(outputs) BETWEEN 0 AND 1))
    $check$;

    body := pg_get_functiondef('game_item_craft_admit()'::regprocedure);
    anchor := 'AND r.transformed_item_id IN (12558,12559,12560)';
    IF strpos(body,anchor)=0 THEN RAISE EXCEPTION 'missing empty catch guard'; END IF;
    body := replace(body,anchor,$desert$AND (r.transformed_item_id IN (12558,12559,12560) OR (r.transformed_item_id=13988 AND r.created_xact_id=pg_current_xact_id() AND EXISTS(SELECT 1 FROM game_item_instances rod WHERE rod.item_instance_id=r.tool_item_instance_id AND rod.definition_production_key='oteryn:item.tibia.i3483')))$desert$);
    anchor := 'AND r.transformed_item_id=4609';
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
        RAISE EXCEPTION 'unexpected mechanical fishing proof';
    END IF;
    body := replace(body,anchor,
        'AND r.transformed_item_id IN (4609,4610,4611,4612,4613,4614,4809,4810,4811,4812,4813,4814,21314)');
    anchor := $old$AND NEW.recipe<>'oteryn:skinning.crystal' THEN$old$;
    IF strpos(body,anchor)=0 THEN RAISE EXCEPTION 'missing corpse craft dispatch guard'; END IF;
    body := replace(body,anchor,$new$AND NEW.recipe NOT IN ('oteryn:skinning.crystal','oteryn:fishing.corpse') THEN$new$);
    EXECUTE overlay(body placing E'BEGIN\n'||$arm$
    IF NEW.recipe='oteryn:fishing.corpse' AND (NEW.consume_source OR NOT EXISTS (
        SELECT 1 FROM game_corpse_skinning_records s
        JOIN game_item_mint_receipts m ON m.item_instance_id=s.corpse_item_instance_id
        WHERE s.transaction_id=NEW.transaction_id AND s.created_xact_id=pg_current_xact_id()
          AND NEW.before_item->>'definition_production_key' IN ('oteryn:item.tibia.i3483','oteryn:item.tibia.i9306')
          AND (s.before_item->>'world_id')::uuid=NEW.world_id
          AND s.before_item->>'definition_production_key'='oteryn:item.tibia.i9582'
          AND s.spent_key='oteryn:item.tibia.i9583'
          AND m.transaction_id=(s.before_item->>'minted_transaction_id')::uuid
          AND m.loot_purpose_key='CORPSE_MATERIALIZATION' AND m.draw_ordinal=0
          AND (m.corpse_top_damage_character_id IS NULL OR m.corpse_top_damage_character_id=NEW.character_id)))
    THEN RAISE EXCEPTION 'corpse fishing requires an exact owned elemental corpse' USING ERRCODE='23514'; END IF;
    $arm$ FROM regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i') FOR 5);

    FOREACH fn IN ARRAY ARRAY['game_item_instance_guard()', 'game_item_instance_change_proven()',
                           'game_item_craft_complete(uuid)', 'game_corpse_skinning_complete()']
    LOOP
        body := pg_get_functiondef(fn::regprocedure);
        IF fn='game_item_craft_complete(uuid)' THEN
            anchor := $old$r.recipe='oteryn:skinning.crystal'$old$;
            IF strpos(body,anchor)=0 THEN RAISE EXCEPTION 'missing corpse craft completion guard'; END IF;
            EXECUTE replace(body,anchor,$new$r.recipe IN ('oteryn:skinning.crystal','oteryn:fishing.corpse')$new$);
        ELSIF fn='game_corpse_skinning_complete()' THEN
            anchor := $old$AND c.before_item->>'definition_production_key' IN ('oteryn:item.tibia.i5908','oteryn:item.tibia.i5942')$old$;
            -- 2847 already parenthesizes the skinning tool admission and adds its timed check.
            anchor := substring(anchor FROM 5);
            IF strpos(body,anchor)=0 THEN RAISE EXCEPTION 'missing corpse tool completion guard'; END IF;
            body := replace(body,anchor,$new$((c.recipe='oteryn:skinning.crystal' AND
              c.before_item->>'definition_production_key' IN ('oteryn:item.tibia.i5908','oteryn:item.tibia.i5942'))
              OR (c.recipe='oteryn:fishing.corpse' AND c.before_item->>'definition_production_key'
                  IN ('oteryn:item.tibia.i3483','oteryn:item.tibia.i9306')))$new$);
            body := replace(body,$old$OR c.before_item->>'definition_production_key'='oteryn:item.tibia.i5942'$old$,
              $new$OR c.before_item->>'definition_production_key'='oteryn:item.tibia.i5942'
                   OR c.recipe='oteryn:fishing.corpse'$new$);
            EXECUTE replace(body,$old$c.recipe='oteryn:skinning.crystal'
$old$,
                $new$c.recipe IN ('oteryn:skinning.crystal','oteryn:fishing.corpse')
$new$);
        ELSE
            anchor := $old$c.recipe='oteryn:skinning.crystal'$old$;
            IF strpos(body,anchor)=0 THEN RAISE EXCEPTION 'missing corpse transition guard in %',fn; END IF;
            EXECUTE replace(body,anchor,$new$c.recipe IN ('oteryn:skinning.crystal','oteryn:fishing.corpse')$new$);
        END IF;
    END LOOP;
END $migration$;
