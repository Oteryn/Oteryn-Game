-- The dog collar stays with its owner: the Noodles escort presents it and takes nothing.
-- 3811 records the selected instance and its USE intent on the escort action, but the
-- carried USE guard had no arm for that proof, so every escort was refused at COMMIT.
-- Admit exactly this transition, against exactly its own escort action. Every other
-- carried USE without an input still reaches the consumed-tool rule and is refused.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_quest_carried_use_complete()'::regprocedure);
    anchor CONSTANT TEXT := $anchor$    IF jsonb_typeof(NEW.plan->'take') IS DISTINCT FROM 'array'$anchor$;
    arm CONSTANT TEXT := $arm$    IF NEW.transition_key='oteryn:quest-reward/worldchg-m31/noodles_is_gone/escort' THEN
        -- Row locks leave xmin alone; a write by this transaction sets it. The writer opens no
        -- savepoint here, whose writes would carry another id.
        SELECT a.item_instance_id,a.proof INTO v_input
            FROM game_world_change_escort_actions a
            JOIN game_item_instances i USING(item_instance_id,world_id)
            CROSS JOIN LATERAL game_quest_callback_carried(a.character_id,a.world_id,a.item_instance_id) c
            WHERE (a.character_id,a.cause_id,a.cause_ordinal,a.transition_key)
                =(NEW.character_id,NEW.cause_id,NEW.cause_ordinal,NEW.transition_key)
              AND NOT a.returned AND a.created_xact_id=pg_current_xact_id()
              AND i.lifecycle=1 AND i.definition_family='Item'
              AND i.definition_production_key=NEW.plan->>'carried_item'
              AND i.xmin IS DISTINCT FROM pg_current_xact_id()::xid;
        IF NOT FOUND OR NEW.created_xact_id<>pg_current_xact_id()
            OR NEW.plan->>'carried_item' IS DISTINCT FROM 'oteryn:item.tibia.i14156'
            OR NEW.plan->>'creature_target' IS DISTINCT FROM 'oteryn:npc.noodles'
            OR NEW.plan->'take' IS DISTINCT FROM '[]'::jsonb
            OR NEW.plan->'give' IS DISTINCT FROM 'null'::jsonb
            OR NEW.plan->'present' IS DISTINCT FROM
                '[{"item":"oteryn:item.tibia.i14156","count":1}]'::jsonb THEN
            RAISE EXCEPTION 'world escort lacks its retained collar' USING ERRCODE='23514';
        END IF;
        v_proof:=convert_from(v_input.proof,'UTF8')::jsonb;
        SELECT jsonb_agg(get_byte(uuid_send(v_input.item_instance_id),n) ORDER BY n)
            INTO v_source FROM generate_series(0,15) AS bytes(n);
        IF v_proof #> '{carried_use,source}' IS DISTINCT FROM v_source
            OR (CASE WHEN jsonb_typeof(v_proof #> '{carried_use,intent}')='array' THEN
                jsonb_array_length(v_proof #> '{carried_use,intent}') NOT BETWEEN 1 AND 4096
                OR EXISTS(SELECT 1 FROM jsonb_array_elements(v_proof #> '{carried_use,intent}') value
                    WHERE CASE WHEN value::text ~ '^[0-9]{1,3}$' THEN value::text::integer NOT BETWEEN 0 AND 255 ELSE true END)
                ELSE true END) THEN
            RAISE EXCEPTION 'world escort ingress differs from its collar' USING ERRCODE='23514';
        END IF;
        RETURN NULL;
    END IF;
$arm$;
BEGIN
    IF strpos(body,arm)>0 THEN RETURN; END IF;
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
        RAISE EXCEPTION 'missing carried quest use guard';
    END IF;
    -- pg_get_functiondef keeps the installed search path; REPLACE keeps the privileges.
    EXECUTE replace(body,anchor,arm||anchor);
END $migration$;
