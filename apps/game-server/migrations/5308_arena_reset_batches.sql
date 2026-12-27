-- One arena reset may meet a full player body of 551 items. Retiring all of it in one
-- transaction held the item owner for about two seconds and could exceed the pass, and
-- then started again from nothing. A visit may now commit its items in several batches.
--
-- Each batch is its own row and binding, so every per-item proof still demands the row,
-- the live pit lease, the reservation, the receipt and the audit of its own transaction.
-- Batch 0 is the end of the visit: its row says that nothing is left to reset, as every
-- row written before this migration does.
--
-- A batch takes the deepest items first. It may leave the Ground root and the containers
-- above its items in place, and only then: the root must still be live on the Ground of the
-- leased Channel, and the parent of every retired item either live or retired beside it.
-- Rollback: a new migration that restores the one-transaction proof.
DO $migration$
DECLARE body TEXT; edit RECORD; fk RECORD;
BEGIN
IF EXISTS (SELECT 1 FROM information_schema.columns WHERE table_schema=current_schema()
        AND table_name='game_arena_pit_item_resets' AND column_name='batch') THEN
    RETURN;
END IF;

-- The binding covers the batch number, so its generated column is made again. The binding
-- of batch 0 is the same as before, and the rows that name it stay valid.
FOR fk IN SELECT conrelid::regclass AS child, conname FROM pg_constraint
    WHERE contype='f' AND confrelid='game_arena_pit_item_resets'::regclass LOOP
    EXECUTE format('ALTER TABLE %s DROP CONSTRAINT %I',fk.child,fk.conname);
END LOOP;
ALTER TABLE game_arena_pit_item_resets DROP COLUMN binding;
ALTER TABLE game_arena_pit_item_resets
    ADD COLUMN batch SMALLINT NOT NULL DEFAULT 0 CHECK (batch>=0);
ALTER TABLE game_arena_pit_item_resets
    ADD COLUMN binding BYTEA GENERATED ALWAYS AS (CASE WHEN batch=0
        THEN sha256(uuid_send(run_id) || int2send(pit))
        ELSE sha256(uuid_send(run_id) || int2send(pit) || int2send(batch)) END) STORED PRIMARY KEY,
    ADD CONSTRAINT game_arena_pit_item_resets_batch UNIQUE (run_id,pit,batch);
GRANT INSERT (batch) ON game_arena_pit_item_resets TO oteryn_game_runtime;
ALTER TABLE game_arena_pit_item_removals
    ADD FOREIGN KEY (binding) REFERENCES game_arena_pit_item_resets(binding);
ALTER TABLE game_arena_pit_item_edges
    ADD FOREIGN KEY (binding) REFERENCES game_arena_pit_item_resets(binding);

-- A place that an earlier batch emptied may be filled again before the next one.
FOR fk IN SELECT conname FROM pg_constraint
    WHERE contype='u' AND conrelid='game_arena_pit_item_edges'::regclass LOOP
    EXECUTE format('ALTER TABLE game_arena_pit_item_edges DROP CONSTRAINT %I',fk.conname);
END LOOP;
ALTER TABLE game_arena_pit_item_edges ADD CONSTRAINT game_arena_pit_item_edges_place
    UNIQUE (ground_root_item_instance_id,parent_item_instance_id,placement_ordinal,binding);

body:=pg_get_functiondef('game_arena_reset_item_proven(uuid)'::regprocedure);
FOR edit IN SELECT * FROM (VALUES
    ('DECLARE r game_item_decay_retire_receipts%ROWTYPE;',
     'DECLARE r game_item_decay_retire_receipts%ROWTYPE; root_open BOOLEAN;',1),
    ('IF NOT FOUND THEN RETURN FALSE; END IF;',
     $new$IF NOT FOUND THEN RETURN FALSE; END IF;
    -- An earlier batch leaves the Ground root of its items for a later one.
    root_open:=r.placement_ordinal IS NOT NULL AND EXISTS (
        SELECT 1 FROM game_arena_pit_item_resets p
        JOIN game_item_ground_locations g ON g.item_instance_id=r.ground_root_item_instance_id
        JOIN game_item_instances i ON i.item_instance_id=g.item_instance_id
        WHERE p.binding=r.retirement_binding AND p.batch>0
          AND (g.world_id,g.channel_id,g.scope_kind,g.runtime_scope_ownership_generation)
            =(p.world_id,p.channel_id,1,p.scope_generation)
          AND i.world_id=r.world_id AND i.lifecycle=1 AND i.quantity>0);$new$,1),
    ('JOIN game_arena_pit_item_removals m ON','LEFT JOIN game_arena_pit_item_removals m ON',1),
    ('WHERE p.binding=r.retirement_binding AND p.created_xact_id=pg_current_xact_id()
          AND (p.world_id',
     'WHERE p.binding=r.retirement_binding AND p.created_xact_id=pg_current_xact_id()
          AND (root_open OR m.item_instance_id IS NOT NULL)
          AND (p.world_id',1),
    ('OR NOT EXISTS (SELECT 1 FROM game_item_ground_removal_evidence e',
     'OR NOT root_open AND NOT EXISTS (SELECT 1 FROM game_item_ground_removal_evidence e',1),
    ('OR (r.placement_ordinal IS NOT NULL AND NOT EXISTS (',
     $new$OR (root_open AND NOT EXISTS (
           SELECT 1 FROM game_arena_pit_item_edges e
           JOIN game_item_instances parent ON parent.item_instance_id=e.parent_item_instance_id
           WHERE e.item_instance_id=p_item AND e.binding=r.retirement_binding
             AND e.ground_root_item_instance_id=r.ground_root_item_instance_id
             AND e.placement_ordinal=r.placement_ordinal AND parent.world_id=r.world_id
             AND ((parent.lifecycle=1 AND parent.quantity>0) OR EXISTS (
                 SELECT 1 FROM game_item_decay_retire_receipts beside
                 WHERE beside.item_instance_id=e.parent_item_instance_id
                   AND beside.created_xact_id=pg_current_xact_id() AND beside.cause_kind='ARENA_RESET'
                   AND beside.retirement_binding=e.binding
                   AND beside.ground_root_item_instance_id=e.ground_root_item_instance_id))))
       OR (r.placement_ordinal IS NOT NULL AND NOT root_open AND NOT EXISTS ($new$,1),
    -- What an earlier batch took was proven when it committed.
    ('FROM game_arena_pit_item_edges e WHERE e.ground_root_item_instance_id=p_item',
     'FROM game_arena_pit_item_edges e WHERE e.ground_root_item_instance_id=p_item
             AND e.binding=r.retirement_binding',2)
) AS edits(old,new,times) LOOP
    IF (length(body)-length(replace(body,edit.old,'')))/length(edit.old)<>edit.times THEN
        RAISE EXCEPTION 'arena retirement proof changed at: %',edit.old;
    END IF;
    body:=replace(body,edit.old,edit.new);
END LOOP;
EXECUTE body;

-- One visit takes one top per cell, also when its batches ran before and after a restart.
body:=pg_get_functiondef('game_arena_reset_ground_top()'::regprocedure);
IF (length(body)-length(replace(body,'INSERT INTO game_arena_pit_item_removals(','')))
    /length('INSERT INTO game_arena_pit_item_removals(')<>1 THEN
    RAISE EXCEPTION 'arena Ground top proof changed';
END IF;
EXECUTE replace(body,'INSERT INTO game_arena_pit_item_removals(',
    $new$IF EXISTS (SELECT 1 FROM game_arena_pit_item_resets p
        JOIN game_arena_pit_item_removals m ON m.binding=p.binding
        WHERE p.run_id=visit.run_id AND p.pit=visit.pit
          AND m.cell=substring(OLD.spatial_position FOR 8)) THEN
        RAISE EXCEPTION 'arena item reset already took the top of this cell' USING ERRCODE='23514';
    END IF;
    INSERT INTO game_arena_pit_item_removals($new$);
END
$migration$;
