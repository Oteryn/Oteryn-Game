-- Keep the loop's existing deferred conservation check for every ordinary move.
-- A one-unit tool can break only if its immutable NPC mint named that exact
-- definition as fragile and this request retired that whole carried instance.
DO $migration$
DECLARE
    body text := pg_get_functiondef('game_item_loop_receipt_proven()'::regprocedure);
    anchor text := 'OR (v_before <> v_after AND NOT (';
BEGIN
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'unexpected loop conservation proof';
    END IF;
    EXECUTE replace(body,anchor,anchor || $proof$
        (NEW.operation IN (1,4) AND NEW.line_count=1
         AND NEW.created_xact_id=pg_current_xact_id()
         AND EXISTS (
            SELECT 1 FROM game_item_loop_move_lines l
            JOIN game_item_instances i ON i.item_instance_id=l.item_instance_id
            JOIN game_reward_claim_mint_receipts r ON
                 (r.transaction_id=i.minted_transaction_id AND r.item_instance_id=i.item_instance_id)
                 OR (r.additional_capacity IS NOT NULL AND r.additional_plan @>
                     jsonb_build_array(jsonb_build_object('item_instance_id',i.item_instance_id,
                                                         'transaction_id',i.minted_transaction_id)))
            JOIN game_quest_npc_item_sources s ON s.mint_transaction_id=r.transaction_id
            WHERE l.transaction_id=NEW.transaction_id AND l.created_xact_id=NEW.created_xact_id
              AND l.from_kind IN (1,2) AND l.to_kind=0
              AND l.quantity_before=1 AND l.quantity_after=0
              AND i.lifecycle=2 AND i.last_transaction_id=NEW.transaction_id
              AND l.definition_family='Item'
              AND ((NEW.operation=4 AND convert_from(NEW.intent,'UTF8')::jsonb
                          #> '{request,destination,Ground,spatial_position}' IS NOT NULL)
                OR (NEW.operation=1 AND (convert_from(NEW.intent,'UTF8')::jsonb
                          #>> '{request,destination}'='MainBackpack'
                    OR convert_from(NEW.intent,'UTF8')::jsonb #> '{request,destination,Container}' IS NOT NULL)))
              AND s.plan->>'fragile_item'=l.definition_production_key
              AND convert_from(NEW.intent,'UTF8')::jsonb #> '{request,item}'=to_jsonb(ARRAY(
                SELECT get_byte(uuid_send(l.item_instance_id),n) FROM generate_series(0,15) n ORDER BY n))
              AND NOT EXISTS (SELECT 1 FROM game_item_loop_owner(l.item_instance_id) o
                              WHERE o.owner_character IS NOT NULL)
              AND NOT EXISTS (SELECT 1 FROM game_item_ground_locations g WHERE g.item_instance_id=l.item_instance_id)
         )) OR
$proof$);
END $migration$;
