-- Carried timed USE may spend a charge inside the main backpack tree.
-- The same custody predicate serves the runtime and the commit-time guards.
CREATE FUNCTION game_item_timed_nested_parent(p_parent UUID,p_holder UUID,p_world UUID)
RETURNS BOOLEAN LANGUAGE sql STABLE AS $$
 SELECT EXISTS (
    SELECT 1 FROM game_item_container_slots s
    CROSS JOIN LATERAL game_item_loop_subtree_edges(s.item_instance_id) edge
    CROSS JOIN LATERAL game_item_loop_owner(p_parent) owner
    WHERE s.character_id=p_holder AND s.world_id=p_world
      AND edge.item_instance_id=p_parent AND edge.depth BETWEEN 0 AND 7
      AND (edge.depth=0 OR edge.world_id=p_world)
      AND NOT edge.cyclic AND owner.owner_character=p_holder AND owner.depth=edge.depth
      AND game_item_loop_tree_size(p_holder) <= 500
 );
$$;

-- The nested exception is limited to a one-charge USE with its own
-- same-transaction command receipt. Other checkpoints and expiry owners
-- keep their existing custody proofs.
CREATE FUNCTION game_item_timed_nested_use_proven(w game_item_timed_state_writes,p_parent UUID,p_world UUID)
RETURNS BOOLEAN LANGUAGE sql STABLE AS $$
 SELECT EXISTS (
    SELECT 1 FROM game_item_timed_commands c
    WHERE c.transaction_id=w.transaction_id AND c.character_id=w.holder_character_id
      AND c.item_instance_id=w.item_instance_id AND c.created_xact_id=pg_current_xact_id()
      AND w.created_xact_id=c.created_xact_id
      AND ((w.cause=1 AND w.charges_after=w.charges_before-1
            AND w.remaining_ms_after IS NOT DISTINCT FROM w.remaining_ms_before)
           OR (w.cause=3 AND w.charges_before=1))
      AND game_item_timed_nested_parent(p_parent,w.holder_character_id,p_world)
 );
$$;

DO $migration$
DECLARE
 body TEXT;
 begin_at INTEGER;
 anchor CONSTANT TEXT :=
    'OR game_item_dispenser_checkpoint_held(NEW.item_instance_id,NEW.holder_character_id,NEW.transaction_id)';
 -- 0980 put the anchor before every container-entry arm, the expiry burn's
 -- no-contents refusal included; only the two holder arms take the nested USE.
 held CONSTANT TEXT := '('||regexp_replace(anchor,'([().])','\\\1','g')
    ||E' OR EXISTS \\(SELECT 1 FROM game_item_container_entries e\\s+WHERE e\\.item_instance_id = NEW\\.item_instance_id)';
BEGIN
 EXECUTE format('ALTER FUNCTION game_item_timed_nested_parent(UUID,UUID,UUID)
    SECURITY DEFINER SET search_path=pg_catalog,%I,pg_temp',current_schema());
 EXECUTE format('ALTER FUNCTION game_item_timed_nested_use_proven(game_item_timed_state_writes,UUID,UUID)
    SET search_path=pg_catalog,%I,pg_temp',current_schema());

 body:=pg_get_functiondef('game_item_timed_state_write_consistency_guard()'::regprocedure);
 IF (SELECT count(*) FROM regexp_matches(body,held,'g'))<>2 THEN
    RAISE EXCEPTION 'expected checkpoint and transform custody guards';
 END IF;
 EXECUTE regexp_replace(body,held,$arm$OR EXISTS (
     SELECT 1 FROM game_item_nested_entries e
     WHERE e.item_instance_id=NEW.item_instance_id AND e.world_id=item.world_id
       AND (NEW.cause=1 OR NEW.cause=3)
       AND game_item_timed_nested_use_proven(NEW,e.parent_item_instance_id,e.world_id)
 ) \1$arm$,'g');

 body:=pg_get_functiondef('game_item_nested_entry_proven()'::regprocedure);
 begin_at:=regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
 IF begin_at=0 THEN RAISE EXCEPTION 'missing nested entry guard'; END IF;
 EXECUTE overlay(body placing E'BEGIN\n'||$arm$
 IF TG_OP='DELETE' AND EXISTS (
    SELECT 1 FROM game_item_timed_state_writes w JOIN game_item_instances i USING(item_instance_id)
    WHERE w.item_instance_id=OLD.item_instance_id AND w.cause=3
      AND i.world_id=OLD.world_id AND i.last_transaction_id=w.transaction_id
      AND i.lifecycle=2 AND i.quantity=0
      AND NOT EXISTS (
          SELECT 1 FROM game_item_nested_entries child
          WHERE child.parent_item_instance_id=OLD.item_instance_id
      )
      AND game_item_timed_nested_use_proven(w,OLD.parent_item_instance_id,OLD.world_id)
 ) THEN RETURN NULL; END IF;
 $arm$ from begin_at for 5);
END $migration$;

REVOKE ALL ON FUNCTION game_item_timed_nested_parent(UUID,UUID,UUID),
 game_item_timed_nested_use_proven(game_item_timed_state_writes,UUID,UUID) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_item_timed_nested_parent(UUID,UUID,UUID) TO oteryn_game_runtime;
