-- A shovel on sand may find one scarab coin and leaves the sand as it is.
--
-- The craft proof of 4330 keeps a gathering tool only for the tools it names. This adds the
-- shovels, for this one coin and with the terrain receipt of the same transaction.
-- Rollback: a new migration that takes the arm out again. Stored coins stay valid.
DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_item_craft_admit()'::regprocedure);
    anchor CONSTANT TEXT := $old$OR (tool.definition_production_key='oteryn:item.tibia.i3483'$old$;
BEGIN
    IF (length(body) - length(replace(body, anchor, ''))) / length(anchor) <> 1 THEN
        RAISE EXCEPTION 'unexpected retained gathering tool proof';
    END IF;
    EXECUTE replace(body, anchor, $new$OR (tool.definition_production_key IN ('oteryn:item.tibia.i3457','oteryn:item.tibia.i5710','oteryn:item.tibia.i9594','oteryn:item.tibia.i9596','oteryn:item.tibia.i9598')
                                AND r.transformed_item_id=231
                                AND r.created_xact_id=pg_current_xact_id()
                                AND jsonb_array_length(NEW.outputs)=1
                                AND NEW.outputs->0->>'key'='oteryn:item.tibia.i3042'
                                AND NEW.outputs->0->>'count'='1')
                            $new$ || anchor);
END $migration$;
