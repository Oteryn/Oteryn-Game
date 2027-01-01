-- Single visible stack on ordinary dropped Ground or under a dropped container.
-- Keep its location and the actor's current cell with the immutable conversion.
ALTER TABLE game_character_stash_item_lines
    ADD COLUMN ground_before jsonb,
    ADD COLUMN ground_actor bytea,
    ADD CHECK ((ground_before IS NULL)=(ground_actor IS NULL)),
    ADD CHECK (ground_actor IS NULL OR (direction=1 AND octet_length(ground_actor)=10));
-- This immutable predicate only compares two encoded cells. It reads no tables.
GRANT EXECUTE ON FUNCTION game_ground_container_reachable(bytea,bytea) TO oteryn_game_runtime;

DO $migration$
DECLARE body text; anchor text;
BEGIN
    body:=pg_get_functiondef('game_stash_admit()'::regprocedure);
    anchor:='IF NEW.direction=1 THEN';
    IF position(anchor IN body)=0 THEN RAISE EXCEPTION 'stash admission changed'; END IF;
    body:=replace(body,anchor,anchor || $source$
    IF NEW.ground_before IS NOT NULL AND (
        r.command_type IS DISTINCT FROM 79 OR r.container_ordinal<>0 OR r.batch_ordinal<>0
        OR r.house_key IS NOT NULL OR r.original_fence IS NULL
        OR NOT EXISTS (
            SELECT 1 FROM game_ground_container_root(NEW.item_instance_id) tree
            JOIN game_item_ground_locations loc ON loc.item_instance_id=tree.root
            JOIN game_item_instances root_item ON root_item.item_instance_id=tree.root
            WHERE to_jsonb(loc)=NEW.ground_before AND loc.world_id=r.world_id AND loc.scope_kind=1
              AND loc.stack_ordinal IS NOT NULL AND root_item.lifecycle=1
              AND substring(r.original_fence FROM 1 FOR 33)=uuid_send(loc.world_id)||decode('01','hex')||uuid_send(loc.channel_id)
              AND loc.runtime_scope_ownership_generation=(
                  SELECT sum(get_byte(r.original_fence,49+idx)::numeric*power(256::numeric,idx))
                  FROM generate_series(0,7) idx)
              AND game_ground_container_reachable(loc.spatial_position,NEW.ground_actor)
              AND game_item_loop_drop_ref(loc.corpse_ref)
              AND NOT EXISTS(SELECT 1 FROM game_item_mint_receipts m
                   WHERE m.item_instance_id=tree.root AND m.loot_purpose_key='CORPSE_MATERIALIZATION')
              AND NOT EXISTS(SELECT 1 FROM game_item_bindings b WHERE b.item_instance_id=NEW.item_instance_id)
              AND ((tree.depth=0 AND NEW.parent_item_instance_id=tree.root AND NEW.placement_ordinal=loc.stack_ordinal)
                OR (tree.depth>0 AND EXISTS(
                    SELECT 1 FROM game_item_nested_entries child WHERE child.item_instance_id=NEW.item_instance_id
                      AND child.parent_item_instance_id=NEW.parent_item_instance_id
                      AND child.world_id=r.world_id AND child.placement_ordinal=NEW.placement_ordinal)))
        )
    ) THEN RAISE EXCEPTION 'stash requires current reachable dropped item' USING ERRCODE='23514'; END IF;
$source$);
    anchor:='OR (NOT game_stash_carried_placement(i.item_instance_id,NEW.parent_item_instance_id,NEW.placement_ordinal,r.character_id,r.world_id)';
    IF position(anchor IN body)=0 THEN RAISE EXCEPTION 'stash placement changed'; END IF;
    EXECUTE replace(body,anchor,$source$OR (NEW.ground_before IS NOT NULL AND NEW.quantity<>i.quantity)
       OR (NEW.ground_before IS NULL AND NOT game_stash_carried_placement(i.item_instance_id,NEW.parent_item_instance_id,NEW.placement_ordinal,r.character_id,r.world_id)$source$);

    body:=pg_get_functiondef('game_stash_complete(uuid)'::regprocedure);
    anchor:='IF l.direction=1 THEN';
    IF position(anchor IN body)=0 THEN RAISE EXCEPTION 'stash completion changed'; END IF;
    EXECUTE replace(body,anchor,anchor || $proof$
   IF l.ground_before IS NOT NULL AND (
       i.lifecycle<>2 OR i.quantity<>0 OR i.last_transaction_id IS DISTINCT FROM p_transaction
       OR EXISTS(SELECT 1 FROM game_item_ground_locations rem WHERE rem.item_instance_id=i.item_instance_id)
       OR (SELECT count(*) FROM game_character_stash_item_lines WHERE transaction_id=p_transaction)<>1
   ) THEN RAISE EXCEPTION 'ground stow must retire exactly one whole stack' USING ERRCODE='23514'; END IF;
$proof$);

    body:=pg_get_functiondef('game_item_ground_removal_proven()'::regprocedure);
    IF position('BEGIN' IN body)=0 THEN RAISE EXCEPTION 'ground removal changed'; END IF;
    EXECUTE regexp_replace(body,'\mBEGIN\M',$proof$BEGIN
 IF TG_OP='DELETE' AND EXISTS (
    SELECT 1 FROM game_character_stash_item_lines l
    JOIN game_character_stash_operations r ON r.transaction_id=l.transaction_id
    JOIN game_item_instances i ON i.item_instance_id=l.item_instance_id
    WHERE l.direction=1 AND r.action=2 AND r.outcome=2 AND r.world_id=OLD.world_id
      AND l.item_instance_id=OLD.item_instance_id AND l.parent_item_instance_id=OLD.item_instance_id
      AND l.ground_before=to_jsonb(OLD) AND l.placement_ordinal=OLD.stack_ordinal
      AND i.lifecycle=2 AND i.quantity=0 AND i.last_transaction_id=l.transaction_id
      AND r.created_xact_id=pg_current_xact_id() AND l.created_xact_id=pg_current_xact_id()
 ) THEN RETURN NULL; END IF;
$proof$,'i');
END $migration$;
