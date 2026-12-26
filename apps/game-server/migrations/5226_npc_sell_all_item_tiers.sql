-- Crystal 201189f8 npc.cpp skips an item with a forge tier when it sells to an NPC, and so does
-- the sale plan (npc_trade.rs). The trade guard still demanded that a sell-all leaves no
-- default stack of the item in the backpack, and a forged item counted as one. A forged item
-- is not a default stack, like a filled container, a timed or an imbued item.
DO $npc_sell_all_item_tiers$
DECLARE
    body TEXT := pg_get_functiondef('game_npc_trade_consistency_guard()'::regprocedure);
    anchor CONSTANT TEXT := $anchor$           AND NOT EXISTS (SELECT 1 FROM game_item_imbuements b
                            WHERE b.item_instance_id = i.item_instance_id))) THEN$anchor$;
    replacement CONSTANT TEXT := $replacement$           AND NOT EXISTS (SELECT 1 FROM game_item_tiers t
                            WHERE t.item_instance_id = i.item_instance_id)
           AND NOT EXISTS (SELECT 1 FROM game_item_imbuements b
                            WHERE b.item_instance_id = i.item_instance_id))) THEN$replacement$;
BEGIN
    IF strpos(body, replacement) > 0 THEN
        RETURN;
    END IF;
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'NPC sell-all consistency check changed';
    END IF;
    -- pg_get_functiondef keeps the installed search path and privileges.
    EXECUTE replace(body, anchor, replacement);
END $npc_sell_all_item_tiers$;
