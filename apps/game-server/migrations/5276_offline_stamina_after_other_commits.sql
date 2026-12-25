-- The planner grants offline stamina while the predecessor's logout receipt is still the
-- latest build-carrying one. game_training_set_stamina also demanded that nothing else had
-- moved the Character revision since that logout, so a commit that leaves the build alone
-- (a House, market or mail settlement, for example) refused the settlement at every login
-- and kept the Character out. The function now asks what the planner asks: no later build
-- receipt and no later death that changed the build.
DO $migration$
DECLARE
    body TEXT:=pg_get_functiondef('game_training_set_stamina(uuid,uuid,integer)'::regprocedure);
    old CONSTANT TEXT:=$old$   AND b.committed_character_revision=v_receipt.original_character_revision
$old$;
BEGIN
    IF (length(body)-length(replace(body,old,'')))/length(old)<>1 THEN
        RAISE EXCEPTION 'training stamina recovery condition changed';
    END IF;
    EXECUTE replace(body,old,$new$   AND b.character_id=v_receipt.character_id
   AND b.committed_character_revision<=v_receipt.original_character_revision
   AND NOT EXISTS (SELECT 1 FROM game_character_build_receipts later
    WHERE later.character_id=b.character_id
     AND later.committed_character_revision>b.committed_character_revision
     AND later.committed_character_revision<=v_receipt.original_character_revision)
   AND NOT EXISTS (SELECT 1 FROM game_character_death_receipts death
    WHERE death.character_id=b.character_id AND death.vocation IS NOT NULL
     AND death.committed_character_revision>b.committed_character_revision
     AND death.committed_character_revision<=v_receipt.original_character_revision)
$new$);
END $migration$;
