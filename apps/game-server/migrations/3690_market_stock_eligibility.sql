-- Market stock and settlement share the same ordered candidate window and exclusions.
CREATE FUNCTION game_market_stock_candidates(
    p_world UUID, p_character UUID, p_town INTEGER, p_keys TEXT[], p_revisions TEXT[],
    p_escrow_offer UUID, p_recheck_item UUID DEFAULT NULL
) RETURNS TABLE (
    instance game_item_instances, location JSONB, sort_box INTEGER, sort_ordinal NUMERIC,
    eligible BOOLEAN, depot_units BIGINT
) LANGUAGE sql STABLE AS $$
    WITH candidates AS (
        SELECT i AS instance, to_jsonb(d) AS location, d.box_number::integer AS sort_box,
               d.ordinal AS sort_ordinal
        FROM game_item_character_depot_locations d
        JOIN game_item_instances i USING (item_instance_id, world_id)
        JOIN unnest(p_keys, p_revisions) AS active(key, revision)
          ON (i.definition_production_key, i.definition_revision_ref) = (active.key, active.revision)
        WHERE p_escrow_offer IS NULL AND d.world_id = p_world
          AND d.character_id = p_character AND d.town_id = p_town AND i.lifecycle = 1
          AND (p_recheck_item IS NULL OR i.item_instance_id = p_recheck_item)
        UNION ALL
        SELECT i, to_jsonb(e), 0, e.ordinal
        FROM game_item_market_escrow_locations e
        JOIN game_item_instances i USING (item_instance_id, world_id)
        WHERE e.offer_id = p_escrow_offer AND e.world_id = p_world AND i.lifecycle = 1
          AND (p_recheck_item IS NULL OR i.item_instance_id = p_recheck_item)
    ), ranked AS (
        SELECT c.*,
               CASE WHEN p_escrow_offer IS NULL THEN (c.instance).definition_production_key END AS key,
               CASE WHEN p_escrow_offer IS NULL THEN (c.instance).definition_revision_ref END AS revision,
               row_number() OVER (
                   PARTITION BY CASE WHEN p_escrow_offer IS NULL THEN (c.instance).definition_production_key END,
                                CASE WHEN p_escrow_offer IS NULL THEN (c.instance).definition_revision_ref END
                   ORDER BY c.sort_box, c.sort_ordinal, (c.instance).item_instance_id
               ) AS candidate_number
        FROM candidates c
    ), qualified AS (
        SELECT r.*,
               NOT EXISTS(SELECT 1 FROM game_item_bindings WHERE item_instance_id = (r.instance).item_instance_id)
               AND NOT EXISTS(SELECT 1 FROM game_item_keys WHERE item_instance_id = (r.instance).item_instance_id)
               AND NOT EXISTS(SELECT 1 FROM game_item_texts WHERE item_instance_id = (r.instance).item_instance_id)
               AND NOT EXISTS(SELECT 1 FROM game_item_timed_states WHERE item_instance_id = (r.instance).item_instance_id)
               AND NOT EXISTS(SELECT 1 FROM game_item_imbuements WHERE item_instance_id = (r.instance).item_instance_id)
               AND NOT EXISTS(SELECT 1 FROM game_item_tiers WHERE item_instance_id = (r.instance).item_instance_id AND tier <> 0)
               AND NOT EXISTS(SELECT 1 FROM game_spell_item_temporal_schedules WHERE item_instance_id = (r.instance).item_instance_id)
               AND NOT EXISTS(SELECT 1 FROM game_spell_field_temporal_schedules WHERE item_instance_id = (r.instance).item_instance_id)
               AND NOT EXISTS(SELECT 1 FROM game_item_container_entries WHERE parent_item_instance_id = (r.instance).item_instance_id)
               AND NOT EXISTS(SELECT 1 FROM game_item_nested_entries WHERE parent_item_instance_id = (r.instance).item_instance_id)
               AS eligible
        FROM ranked r
        -- Preserve 0191's candidate window before applying exclusions.
        WHERE r.candidate_number <= 101
    ), stock AS (
        SELECT q.*,
               count(*) FILTER (WHERE q.eligible) OVER ordered AS eligible_count,
               sum((q.instance).quantity) FILTER (WHERE q.eligible) OVER ordered AS total
        FROM qualified q
        WINDOW ordered AS (
            PARTITION BY q.key, q.revision ORDER BY q.candidate_number
            ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW
        )
    )
    SELECT s.instance, s.location, s.sort_box, s.sort_ordinal, s.eligible,
           CASE WHEN p_escrow_offer IS NULL AND s.eligible AND s.eligible_count <= 100
                THEN greatest(0, least((s.instance).quantity, 64000 - s.total + (s.instance).quantity))::bigint
                ELSE 0 END
    FROM stock s
$$;
REVOKE ALL ON FUNCTION game_market_stock_candidates(UUID,UUID,INTEGER,TEXT[],TEXT[],UUID,UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_market_stock_candidates(UUID,UUID,INTEGER,TEXT[],TEXT[],UUID,UUID) TO oteryn_game_runtime;

-- Patch only the selector in the installed writer, preserving the fee update in 0296.
DO $migration$
DECLARE
    body TEXT;
    updated TEXT;
    first_line CONSTANT TEXT := '   FOR item IN SELECT i.*,to_jsonb(d) location,d.box_number sort_box,d.ordinal sort_ordinal FROM game_item_instances i';
    next_line CONSTANT TEXT := '    IF jsonb_array_length(selected)=100 THEN RAISE EXCEPTION USING ERRCODE=''OM008''; END IF;';
    first_pos INTEGER;
    next_pos INTEGER;
    replacement CONSTANT TEXT := $replacement$   FOR item IN
    SELECT (stock.instance).*, stock.location, stock.sort_box, stock.sort_ordinal
    FROM game_market_stock_candidates(w,source_character,town,ARRAY[key],ARRAY[rev],
         CASE WHEN source_character IS NULL THEN o END) stock
    ORDER BY stock.sort_box,stock.sort_ordinal,(stock.instance).item_instance_id LOOP
    EXIT WHEN left_units=0;
    PERFORM 1 FROM game_item_instances WHERE item_instance_id=item.item_instance_id FOR UPDATE;
    IF NOT EXISTS (
     SELECT 1 FROM game_market_stock_candidates(w,source_character,town,ARRAY[key],ARRAY[rev],
          CASE WHEN source_character IS NULL THEN o END,item.item_instance_id) locked
     WHERE locked.eligible
    ) THEN CONTINUE; END IF;$replacement$;
BEGIN
    SELECT pg_get_functiondef(
        'game_market_write(uuid,uuid,uuid,numeric,numeric,numeric,uuid,smallint,uuid,text,text,smallint,integer,bigint,boolean,integer,bytea,bytea)'::regprocedure
    ) INTO STRICT body;
    first_pos := strpos(body, first_line);
    next_pos := strpos(body, next_line);
    IF first_pos = 0 OR next_pos <= first_pos THEN
        RAISE EXCEPTION 'expected Market settlement candidate loop was not found';
    END IF;
    updated := substr(body, 1, first_pos - 1) || replacement || chr(10) || substr(body, next_pos);
    EXECUTE updated;
END $migration$;
