-- Preserve the existing absolute deadline proof chain. A wheel's clock starts
-- at Miraia's exact purchase MINT, including wheels minted before this upgrade.
DO $migration$
DECLARE body TEXT; begin_at INT;
    movement_arm CONSTANT TEXT := 'AND NOT game_temple_scroll_moves(NEW.item_instance_id)';
    conservation CONSTANT TEXT := 'OR v_before <> v_after';
BEGIN
    body := pg_get_functiondef('game_spell_item_temporal_schedule_proven()'::regprocedure);
    begin_at := regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
    IF begin_at=0 THEN RAISE EXCEPTION 'missing absolute Item deadline proof'; END IF;
    EXECUTE overlay(body placing E'BEGIN\n' || $proof$
    IF NEW.definition_production_key='oteryn:item.tibia.i169' THEN
        IF (NEW.definition_family,NEW.definition_revision,NEW.source_ordinal,NEW.duration_millis)
             =('Item','definition-r1',1,1800000)
            AND (NEW.target_family,NEW.target_production_key,NEW.target_revision)
             =('Item','oteryn:item.tibia.i3120','definition-r1')
            AND NEW.created_xact_id=pg_current_xact_id()
            AND EXISTS (
                SELECT 1 FROM game_quest_reward_sources s
                JOIN game_reward_claim_mint_receipts r ON r.transaction_id=s.mint_transaction_id
                JOIN game_item_instances i USING(item_instance_id)
                WHERE s.transition_key IN ('oteryn:quest-reward/chosen/trader/buy-cheese',
                                           'oteryn:quest-reward/chosen/trader/replace-cheese')
                  AND s.plan #>> '{give,item}'=NEW.definition_production_key
                  AND (r.character_id,r.game_session_id,r.command_id)=(s.character_id,s.cause_id,s.cause_ordinal)
                  AND r.transaction_id=NEW.source_transaction_id AND r.item_instance_id=NEW.item_instance_id
                  AND r.claim_revision_ref='sha256:'||encode(NEW.content_digest,'hex')
                  AND (i.definition_family,i.definition_production_key,i.definition_revision_ref)
                    =(NEW.definition_family,NEW.definition_production_key,NEW.definition_revision)
                  AND i.minted_transaction_id=r.transaction_id AND i.lifecycle=1 AND i.quantity=1
                  AND NEW.expires_at_unix_ms=r.occurred_at+NEW.duration_millis
                  AND r.created_xact_id=s.created_xact_id
                  AND (
                    (s.created_xact_id=NEW.created_xact_id AND s.plan->'mint_decay'=
                        jsonb_build_object('duration_millis',NEW.duration_millis,'target',NEW.target_production_key))
                    OR (s.created_xact_id<>NEW.created_xact_id AND NOT s.plan ? 'mint_decay')
                  )
            ) THEN RETURN NULL; END IF;
        RAISE EXCEPTION 'scarab cheese deadline requires its exact quest mint'
          USING ERRCODE='23514';
    END IF;
$proof$ from begin_at for 5);

    body := pg_get_functiondef('game_quest_reward_complete()'::regprocedure);
    begin_at := regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
    IF begin_at=0 THEN RAISE EXCEPTION 'missing quest source proof'; END IF;
    EXECUTE overlay(body placing E'BEGIN\n' || $proof$
    IF NEW.transition_key IN ('oteryn:quest-reward/chosen/trader/buy-cheese',
                              'oteryn:quest-reward/chosen/trader/replace-cheese')
       AND NOT EXISTS (
          SELECT 1 FROM game_spell_item_temporal_schedules p
          JOIN game_reward_claim_mint_receipts r ON r.transaction_id=NEW.mint_transaction_id
          WHERE p.source_transaction_id=r.transaction_id AND p.item_instance_id=r.item_instance_id
            AND p.created_xact_id=NEW.created_xact_id
            AND p.definition_production_key='oteryn:item.tibia.i169'
       ) THEN
        RAISE EXCEPTION 'scarab cheese mint requires its same-transaction deadline'
          USING ERRCODE='23514';
    END IF;
$proof$ from begin_at for 5);

    body := pg_get_functiondef('game_quest_callback_admit()'::regprocedure);
    begin_at := regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
    IF begin_at=0 THEN RAISE EXCEPTION 'missing quest offering proof'; END IF;
    EXECUTE overlay(body placing E'BEGIN\n' || $proof$
    IF NEW.transition_key='oteryn:quest-reward/chosen/trader/cheese'
       AND NOT EXISTS (
           SELECT 1 FROM game_spell_item_temporal_schedules p
           WHERE p.item_instance_id=NEW.item_instance_id
             AND p.definition_production_key='oteryn:item.tibia.i169'
             AND p.expires_at_unix_ms>floor(extract(epoch FROM statement_timestamp())*1000)::bigint
       ) THEN
        RAISE EXCEPTION 'Rashid requires fresh scarab cheese' USING ERRCODE='23514';
    END IF;
$proof$ from begin_at for 5);

    body := pg_get_functiondef('game_item_loop_line_admit()'::regprocedure);
    IF (length(body)-length(replace(body,movement_arm,'')))/length(movement_arm)<>1 THEN
        RAISE EXCEPTION 'missing absolute Item timer movement proof';
    END IF;
    body := replace(body,movement_arm,movement_arm || $movement$
        AND NOT EXISTS (SELECT 1 FROM game_spell_item_temporal_schedules p
                          WHERE p.item_instance_id=NEW.item_instance_id
                            AND p.definition_production_key='oteryn:item.tibia.i169')
$movement$);
    begin_at := regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
    IF begin_at=0 THEN RAISE EXCEPTION 'missing Item loop admission proof'; END IF;
    EXECUTE overlay(body placing E'BEGIN\n' || $proof$
    IF (NEW.definition_family,NEW.definition_production_key,NEW.definition_revision_ref)
       =('Item','oteryn:item.tibia.i227','definition-r1')
       AND NEW.from_kind IN (1,2) AND NEW.to_kind=3 THEN
        RAISE EXCEPTION 'a dropped fine vase must shatter' USING ERRCODE='23514';
    END IF;
$proof$ from begin_at for 5);

    -- Keep every ordinary conservation and custody proof. The exception is the
    -- one exact, whole carried vase named in the fenced Ground drop request.
    body := pg_get_functiondef('game_item_loop_receipt_proven()'::regprocedure);
    IF (length(body)-length(replace(body,conservation,'')))/length(conservation)<>1 THEN
        RAISE EXCEPTION 'missing Item loop conservation proof';
    END IF;
    EXECUTE replace(body,conservation,$proof$
    OR (v_before <> v_after AND NOT (
        NEW.operation=4 AND NEW.line_count=1 AND NEW.created_xact_id=pg_current_xact_id()
        AND EXISTS (
          SELECT 1 FROM game_item_loop_move_lines l
          WHERE l.transaction_id=NEW.transaction_id AND l.created_xact_id=NEW.created_xact_id
            AND (l.definition_family,l.definition_production_key,l.definition_revision_ref)
               =('Item','oteryn:item.tibia.i227','definition-r1')
            AND l.from_kind IN (1,2) AND l.to_kind=0 AND l.quantity_before=1 AND l.quantity_after=0
            AND convert_from(NEW.intent,'UTF8')::jsonb #> '{request,destination,Ground,spatial_position}'
                IS NOT NULL
            AND convert_from(NEW.intent,'UTF8')::jsonb #> '{request,item}'=to_jsonb(ARRAY(
                SELECT get_byte(uuid_send(l.item_instance_id),n) FROM generate_series(0,15) n ORDER BY n))
            AND NOT EXISTS (SELECT 1 FROM game_item_loop_owner(l.item_instance_id) o
                             WHERE o.owner_character IS NOT NULL)
            AND NOT EXISTS (SELECT 1 FROM game_item_ground_locations g WHERE g.item_instance_id=l.item_instance_id)
        )
    ))
$proof$);
END $migration$;

INSERT INTO game_spell_item_temporal_schedules (
    item_instance_id,source_transaction_id,source_ordinal,duration_millis,
    expires_at_unix_ms,definition_family,definition_production_key,definition_revision,
    content_digest,target_family,target_production_key,target_revision
)
SELECT i.item_instance_id,r.transaction_id,1,1800000,r.occurred_at+1800000,
       i.definition_family,i.definition_production_key,i.definition_revision_ref,
       decode(substr(r.claim_revision_ref,8),'hex'),'Item','oteryn:item.tibia.i3120','definition-r1'
FROM game_quest_reward_sources s
JOIN game_reward_claim_mint_receipts r ON r.transaction_id=s.mint_transaction_id
JOIN game_item_instances i ON i.item_instance_id=r.item_instance_id
WHERE s.transition_key IN ('oteryn:quest-reward/chosen/trader/buy-cheese',
                           'oteryn:quest-reward/chosen/trader/replace-cheese')
  AND s.plan #>> '{give,item}'='oteryn:item.tibia.i169' AND NOT s.plan ? 'mint_decay'
  AND (r.character_id,r.game_session_id,r.command_id)=(s.character_id,s.cause_id,s.cause_ordinal)
  AND r.created_xact_id=s.created_xact_id AND r.claim_revision_ref ~ '^sha256:[0-9a-f]{64}$'
  AND (i.definition_family,i.definition_production_key,i.definition_revision_ref)
    =('Item','oteryn:item.tibia.i169','definition-r1')
  AND i.minted_transaction_id=r.transaction_id AND i.lifecycle=1 AND i.quantity=1
ON CONFLICT (item_instance_id) DO NOTHING;

-- Extend unattended custody handling to transform cheese in place under
-- the same exact-custody and before/after Item receipts as the terminal timers.
-- The installed predicate includes the Cyclops cup (migration 3363).
DO $migration$
DECLARE body TEXT; original TEXT; replacement TEXT; fn TEXT;
    source CONSTANT TEXT := 'oteryn:item.tibia.i169';
    target CONSTANT TEXT := 'oteryn:item.tibia.i3120';
    in_place CONSTANT TEXT := '(p.definition_production_key=%L AND (p.target_family,p.target_production_key,p.target_revision)=(''Item'',%L,''definition-r1''))';
BEGIN
    FOREACH fn IN ARRAY ARRAY['game_temple_scroll_capture(game_item_instances,uuid)',
                              'game_temple_scroll_receipt_proven(game_spell_item_temporal_receipts)',
                              'game_temple_scroll_expire_due(uuid,uuid,numeric,integer)']
    LOOP
        body := pg_get_functiondef(fn::regprocedure);
        IF fn LIKE 'game_temple_scroll_expire_due%' THEN
            original := 'p.definition_production_key IN (''oteryn:item.tibia.i25718'',''oteryn:item.tibia.i4837'',''oteryn:item.tibia.i12804'') AND p.target_family IS NULL';
            replacement := format('((%s) OR %s)', original, format(in_place,source,target));
        ELSE
            original := 'p.definition_production_key NOT IN (''oteryn:item.tibia.i25718'',''oteryn:item.tibia.i4837'',''oteryn:item.tibia.i12804'') OR p.target_family IS NOT NULL';
            replacement := format('((%s) AND NOT %s)', original, format(in_place,source,target));
        END IF;
        IF strpos(body,original)=0 THEN RAISE EXCEPTION 'missing unattended deadline policy in %',fn; END IF;
        body := replace(body,original,replacement);
        IF fn LIKE 'game_temple_scroll_receipt_proven%' THEN
            original := 'OR i.lifecycle<>2 OR i.quantity<>0';
            IF strpos(body,original)=0 THEN RAISE EXCEPTION 'missing unattended final Item proof'; END IF;
            body := replace(body,original,$proof$
    OR (CASE WHEN p.target_family IS NULL THEN i.lifecycle<>2 OR i.quantity<>0
            ELSE i.world_id<>r.world_id OR i.lifecycle<>1 OR i.quantity<>r.quantity_before
              OR (i.definition_family,i.definition_production_key,i.definition_revision_ref)
                 IS DISTINCT FROM (p.target_family,p.target_production_key,p.target_revision)
              OR (SELECT count(*) FROM game_temple_scroll_custody(i.item_instance_id))<>1
              OR NOT EXISTS (SELECT 1 FROM game_temple_scroll_custody(i.item_instance_id) k
                   WHERE (k.kind,k.character_id,k.parent,k.ordinal,k.slot)
                     IS NOT DISTINCT FROM (r.custody_kind,r.character_id,r.source_parent,r.source_ordinal,r.source_slot)
                     AND (k.channel_id IS NULL OR k.channel_id=r.channel_id))
       END)
$proof$);
            original := 'OR EXISTS(SELECT 1 FROM public.game_item_ground_locations WHERE item_instance_id=r.item_instance_id)';
            IF strpos(body,original)=0 THEN RAISE EXCEPTION 'missing terminal custody proof'; END IF;
            body := replace(body,original,'OR (p.target_family IS NULL AND (' || substr(original,4));
            original := 'FROM public.game_bazaar_item_locations WHERE item_instance_id=r.item_instance_id) THEN';
            IF strpos(body,original)=0 THEN RAISE EXCEPTION 'missing terminal bazaar custody proof'; END IF;
            body := replace(body,original,replace(original,') THEN','))) THEN'));
        ELSIF fn LIKE 'game_temple_scroll_expire_due%' THEN
            original := 'k.slot,k.equipment_revision';
            IF strpos(body,original)=0 THEN RAISE EXCEPTION 'missing unattended custody selection'; END IF;
            body := replace(body,original,original||',p.target_production_key,p.target_revision');
            original := 'UPDATE public.game_item_instances SET quantity=0,lifecycle=2,last_transaction_id=tx';
            IF strpos(body,original)=0 THEN RAISE EXCEPTION 'missing unattended update lane'; END IF;
            body := replace(body,original,$writer$
   IF s.target_production_key IS NOT NULL THEN
    UPDATE public.game_item_instances
       SET definition_production_key=s.target_production_key,definition_revision_ref=s.target_revision,
           last_transaction_id=tx
     WHERE item_instance_id=s.item_instance_id AND state_revision=s.state_revision AND lifecycle=1;
    IF NOT FOUND THEN RAISE EXCEPTION 'unattended cheese timer compare-and-change' USING ERRCODE='23514'; END IF;
    IF s.kind=3 THEN
      UPDATE public.game_character_equipment_state SET revision=revision+1,last_transaction_id=tx
        WHERE character_id=s.character_id AND revision=s.equipment_revision;
      IF NOT FOUND THEN RAISE EXCEPTION 'unattended cheese timer equipment epoch' USING ERRCODE='23514'; END IF;
    END IF;
   ELSE
$writer$ || original);
            original := 'IF removed<>1 THEN RAISE EXCEPTION ''temple scroll timer exact custody removal'' USING ERRCODE=''23514''; END IF;';
            IF strpos(body,original)=0 THEN RAISE EXCEPTION 'missing unattended removal proof'; END IF;
            body := replace(body,original,original||E'\n   END IF;');
        END IF;
        EXECUTE body;
    END LOOP;

    body := pg_get_functiondef('game_event_item_timer_ground_current(uuid,uuid,uuid,numeric,bigint)'::regprocedure);
    original := 'AND (EXISTS(SELECT 1 FROM game_spell_field_temporal_schedules';
    IF strpos(body,original)=0 THEN RAISE EXCEPTION 'missing recovered Ground timer proof'; END IF;
    EXECUTE replace(body,original,$ground$
      AND ((game_item_loop_drop_ref(g.corpse_ref) AND EXISTS (
            SELECT 1 FROM game_spell_item_temporal_schedules c
            WHERE c.item_instance_id=p_item AND c.definition_production_key='oteryn:item.tibia.i169'
        )) OR EXISTS(SELECT 1 FROM game_spell_field_temporal_schedules
$ground$);
END $migration$;
