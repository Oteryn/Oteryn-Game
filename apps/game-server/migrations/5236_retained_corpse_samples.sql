-- A sampling tool that stays with its owner: the Spirithunters cage and the Blood Brothers
-- ashes take nothing. Their corpse sample had no accepted tool proof, so COMMIT refused every
-- use. The runtime now records the selected instance in game_quest_carried_presence, the proof
-- that a carried summoning tool already uses (4118). Both guards accept exactly that proof.
-- A sample that consumes its tool keeps the consumed-tool rule.
DO $migration$
DECLARE body TEXT; edit RECORD;
BEGIN
    body:=pg_get_functiondef('game_quest_carried_use_complete()'::regprocedure);
    IF strpos(body,'v_retained_sample')=0 THEN
        FOR edit IN SELECT * FROM (VALUES
            ('DECLARE v_input RECORD;',
             $new$DECLARE v_retained_sample CONSTANT BOOLEAN:=COALESCE(
        jsonb_typeof(NEW.plan->'corpse_target')='object'
        AND NEW.plan #> '{corpse_target,transform}' IS NULL
        AND NEW.plan->'take'='[]'::jsonb,false);
    v_input RECORD;$new$),
            ($old$    IF NEW.plan ? 'temporary_creature' THEN$old$,
             $new$    IF NEW.plan ? 'temporary_creature' OR v_retained_sample THEN$new$),
            ($old$            OR jsonb_typeof(NEW.plan->'temporary_creature') IS DISTINCT FROM 'object'$old$,
             $new$            OR (NEW.plan ? 'temporary_creature'
                AND jsonb_typeof(NEW.plan->'temporary_creature') IS DISTINCT FROM 'object')$new$)
        ) v(old,new) LOOP
            IF (length(body)-length(replace(body,edit.old,'')))/length(edit.old)<>1 THEN
                RAISE EXCEPTION 'carried quest use guard changed: %',edit.old;
            END IF;
            body:=replace(body,edit.old,edit.new);
        END LOOP;
        EXECUTE body;
    END IF;

    body:=pg_get_functiondef('game_quest_corpse_sample_complete()'::regprocedure);
    IF strpos(body,'corpse sample lacks its retained tool')=0 THEN
        FOR edit IN SELECT * FROM (VALUES
            (E' IF sample_row.decay_transaction_id IS NOT NULL THEN\n',
             $new$ IF source_row.plan->'take'='[]'::jsonb AND NOT EXISTS(
  SELECT 1 FROM game_quest_carried_presence p
  WHERE (p.character_id,p.cause_id,p.cause_ordinal,p.transition_key)
    =(NEW.character_id,NEW.cause_id,NEW.cause_ordinal,NEW.transition_key)
   AND p.item_instance_id=sample_row.source_item AND p.ingress=sample_row.ingress
   AND p.before_item->>'world_id'=sample_row.world_id::TEXT
   AND p.created_xact_id=pg_current_xact_id())
 THEN RAISE EXCEPTION 'corpse sample lacks its retained tool' USING ERRCODE='23514'; END IF;
 IF sample_row.decay_transaction_id IS NOT NULL THEN
$new$),
            (' SELECT * INTO input_row FROM game_quest_callback_consumptions c',
             $new$ IF source_row.plan->'take'='[]'::jsonb THEN RETURN NULL; END IF;
 SELECT * INTO input_row FROM game_quest_callback_consumptions c$new$)
        ) v(old,new) LOOP
            IF (length(body)-length(replace(body,edit.old,'')))/length(edit.old)<>1 THEN
                RAISE EXCEPTION 'corpse sample guard changed: %',edit.old;
            END IF;
            body:=replace(body,edit.old,edit.new);
        END LOOP;
        EXECUTE body;
    END IF;
END $migration$;
