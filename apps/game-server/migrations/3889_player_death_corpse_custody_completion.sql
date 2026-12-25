-- Completes the player-death corpse custody of 3888 across loot and
-- retirement. A player corpse holds one full carried inventory: the main
-- backpack with its 500 descendants, nine equipment slots and up to twenty
-- ammunition entries in each hand, so at most 550 direct entries. Ordinary
-- corpses keep their 48-entry limit and their per-scope projection cap.
DO $player_death_corpse_custody_completion$
DECLARE body TEXT; amended TEXT; anchor TEXT; batch_oid OID;
BEGIN
-- A direct reapply leaves the installed definitions intact.
IF pg_get_constraintdef((
 SELECT oid FROM pg_constraint
 WHERE conrelid='game_player_death_item_records'::regclass
   AND conname='game_player_death_corpse_destination'
)) LIKE '%550%' THEN
 RETURN;
END IF;

ALTER TABLE game_player_death_item_records
 DROP CONSTRAINT game_player_death_corpse_destination,
 ADD CONSTRAINT game_player_death_corpse_destination CHECK (
  (destination_corpse_id IS NULL AND destination_ordinal IS NULL AND replacement_bag_id IS NULL)
  OR (operation=1 AND destination_corpse_id IS NOT NULL AND destination_corpse_id<>item_instance_id
      AND destination_ordinal IS NOT NULL AND destination_ordinal BETWEEN 1 AND 550
      AND (replacement_bag_id IS NOT NULL)=(source_slot=9)));

-- The player loss proof has a separate bound of one carried inventory.
body:=pg_get_functiondef('game_item_corpse_container_entry_proven()'::regprocedure);
amended:=replace(body,'NEW.parent_item_instance_id) > 48 THEN',
 'NEW.parent_item_instance_id) > (CASE WHEN game_player_death_corpse_custody(NEW.placed_transaction_id) THEN 550 ELSE 48 END) THEN');
IF body=amended THEN RAISE EXCEPTION 'corpse entry capacity guard changed'; END IF;
EXECUTE amended;

-- Migration 3355 already widened the retire ordinal columns for nested decay
-- edges, so only the direct-entry decay proof needs the larger player bound.
-- Player bodies also stay outside the per-scope corpse projection cap.
body:=pg_get_functiondef('game_item_decay_retire_consistency_guard()'::regprocedure);
amended:=replace(body,'AND cre.placement_ordinal<=48)',$arm$AND cre.placement_ordinal<=CASE WHEN EXISTS (
                  SELECT 1 FROM game_item_mint_receipts pm
                   WHERE pm.item_instance_id=NEW.corpse_item_instance_id
                     AND pm.loot_table_family='PlayerDeath' AND pm.loot_purpose_key='CORPSE_MATERIALIZATION'
                 ) THEN 550 ELSE 48 END)$arm$);
IF body=amended THEN RAISE EXCEPTION 'corpse decay entry bound changed'; END IF;
EXECUTE amended;

body:=pg_get_functiondef('game_corpse_ground_cap_recount(uuid,uuid,uuid)'::regprocedure);
anchor:=$arm$AND m.loot_purpose_key='CORPSE_MATERIALIZATION' AND m.draw_ordinal=0$arm$;
amended:=replace(body,anchor,anchor||$arm$
      AND m.loot_table_family IS DISTINCT FROM 'PlayerDeath'$arm$);
IF body=amended THEN RAISE EXCEPTION 'corpse cap recount changed'; END IF;
EXECUTE amended;

-- 3888 admitted player corpses only inside the damage-priority arm, which
-- Bakragore's null-top-damage proof precedes. Admit them ahead of that proof
-- instead; the Quick Loot source is already scoped to its Channel or Instance.
body:=pg_get_functiondef('game_item_loop_line_admit()'::regprocedure);
amended:=replace(body,'OR cr.loot_table_family=''PlayerDeath'' OR cr.corpse_top_damage_character_id=r.character_id',
 'OR cr.corpse_top_damage_character_id=r.character_id');
IF body=amended THEN RAISE EXCEPTION 'quick loot player corpse arm changed'; END IF;
body:=amended;
amended:=replace(body,'AND (CASE WHEN cr.corpse_top_damage_character_id IS NULL THEN',
 $arm$AND (CASE WHEN cr.loot_table_family='PlayerDeath' THEN TRUE
                WHEN cr.corpse_top_damage_character_id IS NULL THEN$arm$);
IF body=amended THEN RAISE EXCEPTION 'quick loot exclusivity guard changed'; END IF;
EXECUTE amended;

-- The pit reuses carried limits for ordinary Ground roots. For a proven
-- player body the extra outer edge and equipment do not consume that budget.
SELECT oid INTO STRICT batch_oid FROM pg_proc
 WHERE pronamespace=current_schema()::regnamespace AND proname='game_player_death_retire_entries';
body:=pg_get_functiondef(batch_oid);
amended:=replace(body,'n>500',$arm$n>(CASE WHEN p_cause_kind='ARENA_RESET' AND EXISTS (
  SELECT 1 FROM game_item_mint_receipts m WHERE m.item_instance_id=p_root
   AND m.loot_table_family='PlayerDeath' AND m.loot_purpose_key='CORPSE_MATERIALIZATION'
) THEN 550 ELSE 500 END)$arm$);
IF body=amended THEN RAISE EXCEPTION 'pit retirement batch proof changed'; END IF;
EXECUTE amended;

body:=pg_get_functiondef('game_arena_reset_capture_edge()'::regprocedure);
amended:=replace(body,'FOR level IN 1..8 LOOP',$arm$
FOR level IN 1..(CASE WHEN EXISTS (
  SELECT 1 FROM game_item_mint_receipts m WHERE m.item_instance_id=v.ground_root_item_instance_id
   AND m.loot_table_family='PlayerDeath' AND m.loot_purpose_key='CORPSE_MATERIALIZATION'
) THEN 9 ELSE 8 END) LOOP$arm$);
IF body=amended THEN RAISE EXCEPTION 'pit retirement depth proof changed'; END IF;
EXECUTE amended;

body:=pg_get_functiondef('game_arena_reset_item_proven(uuid)'::regprocedure);
amended:=replace(body,'count(*)>500',$arm$count(*)>CASE WHEN EXISTS (
 SELECT 1 FROM game_item_mint_receipts m WHERE m.item_instance_id=p_item
  AND m.loot_table_family='PlayerDeath' AND m.loot_purpose_key='CORPSE_MATERIALIZATION'
) THEN 550 ELSE 500 END$arm$);
IF body=amended THEN RAISE EXCEPTION 'pit retirement size proof changed'; END IF;
body:=amended;
amended:=replace(body,'CASE WHEN bool_and(e.entry_kind=3) THEN 48 ELSE 20 END',
 $arm$CASE WHEN bool_and(e.entry_kind=3) THEN
   CASE WHEN EXISTS (SELECT 1 FROM game_item_mint_receipts m WHERE m.item_instance_id=p_item
      AND m.loot_table_family='PlayerDeath' AND m.loot_purpose_key='CORPSE_MATERIALIZATION') THEN 550 ELSE 48 END
   ELSE 20 END$arm$);
IF body=amended THEN RAISE EXCEPTION 'pit retirement fanout proof changed'; END IF;
EXECUTE amended;
END
$player_death_corpse_custody_completion$;
