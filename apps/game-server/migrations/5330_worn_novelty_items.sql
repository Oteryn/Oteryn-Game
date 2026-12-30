-- Existing use receipts retain their original custody proof.
DO $migration$
DECLARE
    body text;
    signature text;
    anchor text;
    replacement text;
    old_slot integer;
    new_slot integer;
    item_key text;
BEGIN
    FOR signature IN SELECT unnest(ARRAY[
        'source custody',
        'game_item_consume_transform_admit()',
        'game_item_consume_transform_complete(uuid)'
    ]) LOOP
        IF signature = 'source custody' THEN
            SELECT pg_get_expr(conbin, conrelid) INTO STRICT body FROM pg_constraint
            WHERE conrelid = 'game_item_consume_transform_records'::regclass
              AND conname = 'game_item_action_source_custody';
            ALTER TABLE game_item_consume_transform_records DROP CONSTRAINT game_item_action_source_custody;
        ELSE
            body := pg_get_functiondef(signature::regprocedure);
        END IF;
        FOR old_slot, new_slot, item_key IN
            SELECT * FROM (VALUES (2, 7, 'i22767'), (9, 8, 'i9392')) AS slots
        LOOP
            IF signature = 'source custody' THEN
                anchor := format('source_ordinal = (%s)::numeric', old_slot);
                replacement := format('source_ordinal = (%s)::numeric', new_slot);
            ELSE
                anchor := format('(%s,%L', old_slot, 'oteryn:item.tibia.' || item_key);
                replacement := format('(%s,%L', new_slot, 'oteryn:item.tibia.' || item_key);
            END IF;
            IF (length(body) - length(replace(body, anchor, ''))) / length(anchor) <> 1 THEN
                RAISE EXCEPTION 'worn novelty slot layout changed in %', signature;
            END IF;
            body := replace(body, anchor, replacement);
        END LOOP;
        IF signature = 'source custody' THEN
            EXECUTE 'ALTER TABLE game_item_consume_transform_records ADD CONSTRAINT game_item_action_source_custody CHECK ('
                || body || ') NOT VALID';
        ELSE
            EXECUTE body;
        END IF;
    END LOOP;
END $migration$;

-- The deadline travels with the exact instance, including through reconnect and custody changes.
ALTER TABLE game_worn_item_exchanges ADD COLUMN ready_at_ms bigint GENERATED ALWAYS AS (
    CASE WHEN from_key = 'oteryn:item.tibia.i22773' AND to_key = 'oteryn:item.tibia.i22774'
         THEN occurred_at_ms + 3600000 END
) STORED;

DO $migration$
DECLARE
    body text := pg_get_functiondef('game_worn_item_exchange(uuid,numeric,numeric,numeric,text,text,smallint[])'::regprocedure);
    edit record;
BEGIN
    FOR edit IN SELECT * FROM (VALUES
        (' r.transaction_id:=game_character_uuid_v7();', $due$
 IF p_from='oteryn:item.tibia.i22774' AND p_to='oteryn:item.tibia.i22773'
   AND NOT COALESCE((
       SELECT prior.ready_at_ms<=floor(extract(epoch FROM clock_timestamp())*1000)::bigint
       FROM game_worn_item_exchanges prior
       WHERE prior.item_instance_id=i.item_instance_id AND prior.ready_at_ms IS NOT NULL
       ORDER BY prior.ready_at_ms DESC LIMIT 1
   ),false) THEN
  RETURN QUERY SELECT 3::smallint,NULL::uuid,NULL::uuid,NULL::bigint;
  RETURN;
 END IF;
 r.transaction_id:=game_character_uuid_v7();$due$),
        (' INSERT INTO game_worn_item_exchanges SELECT (r).*;', $insert$
 INSERT INTO game_worn_item_exchanges (
  transaction_id,item_instance_id,character_id,game_session_id,command_id,
  from_key,to_key,before_item,slot,equipment_before,occurred_at_ms,created_xact_id
 ) VALUES (
  r.transaction_id,r.item_instance_id,r.character_id,r.game_session_id,r.command_id,
  r.from_key,r.to_key,r.before_item,r.slot,r.equipment_before,r.occurred_at_ms,r.created_xact_id
 );$insert$)
    ) edits(anchor,replacement)
    LOOP
        IF (length(body) - length(replace(body, edit.anchor, ''))) / length(edit.anchor) <> 1 THEN
            RAISE EXCEPTION 'worn exchange layout changed';
        END IF;
        body := replace(body, edit.anchor, edit.replacement);
    END LOOP;
    EXECUTE body;
END $migration$;
