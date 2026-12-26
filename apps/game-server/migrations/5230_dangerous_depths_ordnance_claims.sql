-- Gnomus' two ordnance reports in Dangerous Depths can be repeated, so the server binds
-- their reward to the command (`quest_state/npc_program/hot_cuisine_m42.rs`). The claim
-- key proof of 3335 did not list them and expected the once-only key, so COMMIT refused
-- every ordnance report. The proof now lists both.
DO $ordnance_claims$
DECLARE
    body TEXT := pg_get_functiondef(
        'game_quest_npc_reward_claim_key(JSONB,TEXT,UUID,UUID,NUMERIC)'::regprocedure
    );
    anchor CONSTANT TEXT := $anchor$        'oteryn:quest-npc/dangerous_depths/klom_stonecutter/subterranean-report',
$anchor$;
    admitted CONSTANT TEXT := $admitted$        'oteryn:quest-npc/dangerous_depths/gnomus/report-1',
        'oteryn:quest-npc/dangerous_depths/gnomus/report-2',
$admitted$;
BEGIN
    IF strpos(body, admitted) > 0 THEN
        RETURN;
    END IF;
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
        RAISE EXCEPTION 'NPC reward claim key function changed';
    END IF;
    -- pg_get_functiondef keeps the installed search path and privileges.
    EXECUTE replace(body, anchor, admitted || anchor);
END $ordnance_claims$;
