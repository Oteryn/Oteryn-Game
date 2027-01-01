-- Keep each audit envelope bounded to twenty lines, under one command and xact.
DO $migration$
DECLARE old_name text; body text; anchor text;
BEGIN
    SELECT conname INTO STRICT old_name FROM pg_constraint
    WHERE conrelid='game_character_stash_operations'::regclass AND contype='c'
      AND pg_get_constraintdef(oid) LIKE '%batch_ordinal%'
      AND pg_get_constraintdef(oid) LIKE '%action%'
      AND pg_get_constraintdef(oid) LIKE '%outcome%';
    EXECUTE format('ALTER TABLE game_character_stash_operations DROP CONSTRAINT %I',old_name);
    ALTER TABLE game_character_stash_operations
        ADD CHECK (batch_ordinal=0 OR (outcome=2 AND (action=2 OR
                     (action=3 AND batch_ordinal<=24 AND container_ordinal=0))));

    body:=pg_get_functiondef('game_stash_admit()'::regprocedure);
    anchor:='=(NEW.character_id,NEW.world_id,NEW.intent,2,2)';
    IF position(anchor IN body)=0 THEN RAISE EXCEPTION 'stash predecessor changed'; END IF;
    body:=replace(body,anchor,$batch$=(NEW.character_id,NEW.world_id,NEW.intent,NEW.action,2)
      AND previous.container_ordinal=0
      AND (previous.original_fence,previous.wire_intent,previous.command_type)
        IS NOT DISTINCT FROM (NEW.original_fence,NEW.wire_intent,NEW.command_type)$batch$);
    EXECUTE body;

    body:=pg_get_functiondef('game_stash_complete(uuid)'::regprocedure);
    anchor:='SELECT * INTO e FROM game_character_stash_entries WHERE transaction_id=p_transaction;';
    IF position(anchor IN body)=0 THEN RAISE EXCEPTION 'stash entry changed'; END IF;
    body:=replace(body,anchor,anchor || $chain$
 IF r.action=3 AND r.batch_ordinal>0 AND NOT EXISTS(
    SELECT 1 FROM game_character_stash_operations prev
    JOIN game_character_stash_entries head ON head.transaction_id=prev.transaction_id
    WHERE prev.game_session_id=r.game_session_id AND prev.command_id=r.command_id
      AND prev.batch_ordinal=r.batch_ordinal-1 AND prev.container_ordinal=0
      AND prev.created_xact_id=pg_current_xact_id() AND prev.action=3 AND prev.outcome=2
      AND head.entry_id=e.previous_entry_id AND head.quantity_after=e.quantity_before
      AND (head.definition_key,head.definition_revision)=(e.definition_key,e.definition_revision)
 ) THEN RAISE EXCEPTION 'withdrawal batch requires same balance predecessor' USING ERRCODE='23514'; END IF;
$chain$);
    anchor:=$old$OR NOT EXISTS(SELECT 1 FROM game_item_container_entries c JOIN game_item_container_slots s
          ON s.character_id=c.character_id AND s.item_instance_id=c.parent_item_instance_id
          WHERE c.item_instance_id=i.item_instance_id AND c.character_id=r.character_id AND c.world_id=r.world_id AND s.world_id=r.world_id
            AND c.parent_item_instance_id=l.parent_item_instance_id AND c.placement_ordinal=l.placement_ordinal
            AND c.placed_transaction_id=p_transaction)
     OR (SELECT count(*) FROM game_item_container_entries WHERE parent_item_instance_id=l.parent_item_instance_id)>20$old$;
    IF position(anchor IN body)=0 THEN RAISE EXCEPTION 'stash placement changed'; END IF;
    body:=replace(body,anchor,$new$OR NOT ((EXISTS(SELECT 1 FROM game_item_container_entries c JOIN game_item_container_slots s
          ON s.character_id=c.character_id AND s.item_instance_id=c.parent_item_instance_id
          WHERE c.item_instance_id=i.item_instance_id AND c.character_id=r.character_id AND c.world_id=r.world_id AND s.world_id=r.world_id
            AND c.parent_item_instance_id=l.parent_item_instance_id AND c.placement_ordinal=l.placement_ordinal
            AND c.placed_transaction_id=p_transaction)
     AND (SELECT count(*) FROM game_item_container_entries WHERE parent_item_instance_id=l.parent_item_instance_id)<=20)
        OR (EXISTS (SELECT 1 FROM game_item_nested_entries n
              WHERE n.item_instance_id=i.item_instance_id AND n.world_id=r.world_id
                AND n.parent_item_instance_id=l.parent_item_instance_id
                AND n.placement_ordinal=l.placement_ordinal AND n.placed_transaction_id=p_transaction)
            AND game_stash_carried_placement(i.item_instance_id,l.parent_item_instance_id,l.placement_ordinal,r.character_id,r.world_id)
            AND (SELECT count(*) FROM game_item_nested_entries WHERE parent_item_instance_id=l.parent_item_instance_id)<=20))$new$);
    EXECUTE body;

    body:=pg_get_functiondef('game_item_nested_entry_proven()'::regprocedure);
    IF position('BEGIN' IN body)=0 THEN RAISE EXCEPTION 'nested proof changed'; END IF;
    EXECUTE regexp_replace(body,'\mBEGIN\M',$arm$BEGIN
 IF TG_OP='INSERT' AND EXISTS(
    SELECT 1 FROM game_character_stash_item_lines l
    JOIN game_character_stash_operations r ON r.transaction_id=l.transaction_id
    JOIN game_item_instances i ON i.item_instance_id=l.item_instance_id
    WHERE l.direction=2 AND r.action=3 AND r.outcome=2 AND l.item_instance_id=NEW.item_instance_id
      AND r.world_id=NEW.world_id AND l.parent_item_instance_id=NEW.parent_item_instance_id
      AND l.placement_ordinal=NEW.placement_ordinal AND l.transaction_id=NEW.placed_transaction_id
      AND i.lifecycle=1 AND i.quantity=l.quantity AND i.minted_transaction_id=l.transaction_id
      AND l.created_xact_id=pg_current_xact_id() AND r.created_xact_id=pg_current_xact_id()
      AND game_stash_carried_placement(l.item_instance_id,l.parent_item_instance_id,l.placement_ordinal,r.character_id,r.world_id)
 ) THEN RETURN NULL; END IF;
$arm$,'i');
END $migration$;
