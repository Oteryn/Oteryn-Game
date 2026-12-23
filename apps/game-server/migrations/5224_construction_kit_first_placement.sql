-- Migration 5221 let one construction kit, the oven kit 6371, be placed without an earlier
-- wrap. Every other kit of Crystal 201189f8 construction_kits.lua (CONSTRUCTION_KITS in
-- furniture_catalog.rs) was still refused: a bought kit was never wrapped, so it could not
-- become furniture. The same rule now covers each kit that a player can own here:
--  * the hireling furniture trades sell 42 kits, the oven kit included;
--  * Messenger of Santa sells 2812 and Hairycles sells 5086, 5087 and 5088;
--  * 10207 is Grynch clan goblin loot and 14756 is the Cake Challenge reward.
-- Nothing gives out 2778, 2809, 2810, 9061, 10209, 10216, 10288 or 14741. They stay
-- refused until content gives them out; that change must add their pair here.
--
-- The rule is unchanged. The kit's own definition is its origin, for its one donor target,
-- and only while the item has no wrap history. The conversion keeps the item instance, so
-- one kit becomes one piece of furniture. A placed piece wraps as before (the oven to 6371,
-- the others to the decoration kit 23398; 3513 from kit 2806 and 2986 from kit 2812 cannot be
-- wrapped), and each later unwrap needs the matching wrap.
-- Decoration kits (23398) keep their origin checks.
CREATE OR REPLACE FUNCTION game_house_construction_kit_pair(p_kit TEXT, p_target TEXT) RETURNS BOOLEAN
LANGUAGE sql IMMUTABLE STRICT SET search_path=pg_catalog,pg_temp AS $$
 SELECT EXISTS(SELECT 1 FROM (VALUES
  ('2775','2374'), ('2776','2378'), ('2777','2360'), ('2779','2366'), ('2780','2418'), ('2781','2422'),
  ('2782','2319'), ('2783','2316'), ('2784','2315'), ('2785','2314'), ('2786','2347'), ('2787','2348'),
  ('2788','2350'), ('2789','2433'), ('2790','2441'), ('2791','2449'), ('2792','2524'), ('2793','2523'),
  ('2794','2483'), ('2795','2465'), ('2796','2976'), ('2797','2979'), ('2798','2934'), ('2799','3485'),
  ('2800','2998'), ('2801','2445'), ('2802','2025'), ('2803','2029'), ('2804','2030'), ('2805','2904'),
  ('2806','3513'), ('2807','2959'), ('2808','2963'), ('2811','2982'), ('2812','2986'), ('5086','5046'),
  ('5087','5055'), ('5088','5056'), ('6114','6111'), ('6115','6109'), ('6371','6355'), ('6372','6370'),
  ('7864','7860'), ('10207','10208'), ('14756','14755'), ('17974','18015'), ('17975','18017'), ('17977','18019')
 ) AS pair(kit,target)
 WHERE p_kit='oteryn:item.tibia.i'||pair.kit AND p_target='oteryn:item.tibia.i'||pair.target)
$$;
REVOKE ALL ON FUNCTION game_house_construction_kit_pair(TEXT,TEXT)
 FROM PUBLIC,oteryn_game_runtime,oteryn_game_control;

DO $construction_kit_first_placement$
DECLARE
    target REGPROCEDURE;
    body TEXT;
    anchor TEXT;
    replacement TEXT;
BEGIN
    -- The pair predicate knew only the oven among the construction kits. Wrapping (action 1)
    -- is not changed.
    target := 'game_house_furniture_wrap_pair_before_timers(UUID,TEXT,TEXT,SMALLINT)'::regprocedure;
    body := pg_get_functiondef(target);
    anchor := $anchor$(p_action=2 AND p_before='oteryn:item.tibia.i6371' AND p_after='oteryn:item.tibia.i6355')$anchor$;
    replacement := $replacement$(p_action=2 AND game_house_construction_kit_pair(p_before,p_after))$replacement$;
    IF strpos(body, replacement) = 0 THEN
        IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
            RAISE EXCEPTION 'House furniture pair predicate changed';
        END IF;
        -- pg_get_functiondef keeps the installed search path and privileges.
        EXECUTE replace(body, anchor, replacement);
    END IF;

    -- The writer's first-unwrap origin from migration 5221; its history check stays.
    target := 'game_house_furniture_wrap(UUID,UUID,NUMERIC,NUMERIC,NUMERIC,UUID,NUMERIC,UUID,TEXT,NUMERIC,UUID,NUMERIC,NUMERIC,SMALLINT,BYTEA,BYTEA,TEXT,INTEGER,TEXT)'::regprocedure;
    body := pg_get_functiondef(target);
    anchor := $anchor$(i.definition_production_key='oteryn:item.tibia.i6371' AND p_after='oteryn:item.tibia.i6355'$anchor$;
    replacement := $replacement$(game_house_construction_kit_pair(i.definition_production_key,p_after)$replacement$;
    IF strpos(body, replacement) = 0 THEN
        IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
            RAISE EXCEPTION 'House furniture first-unwrap provenance check changed';
        END IF;
        EXECUTE replace(body, anchor, replacement);
    END IF;
END $construction_kit_first_placement$;
