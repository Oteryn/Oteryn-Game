-- A plain fishing rod on stinking spent water (12560) draws the baitless
-- weighted table: the rod is retained, no bait is spent and the water stays 12560.
DO $migration$
DECLARE body TEXT; anchor TEXT;
BEGIN
    body := pg_get_functiondef('game_item_craft_admit()'::regprocedure);
    anchor := $old$AND tool.definition_production_key IN ('oteryn:item.tibia.i3293','oteryn:item.tibia.i3453','oteryn:item.tibia.i5908','oteryn:item.tibia.i5942','oteryn:item.tibia.i9596'))$old$;
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
        RAISE EXCEPTION 'unexpected retained gathering tool proof';
    END IF;
    EXECUTE replace(body,anchor,$new$AND (tool.definition_production_key IN ('oteryn:item.tibia.i3293','oteryn:item.tibia.i3453','oteryn:item.tibia.i5908','oteryn:item.tibia.i5942','oteryn:item.tibia.i9596')
                            OR (tool.definition_production_key='oteryn:item.tibia.i3483'
                                AND r.transformed_item_id=12560
                                AND r.created_xact_id=pg_current_xact_id()
                                AND jsonb_array_length(NEW.outputs)=1)))$new$);

    -- A no-change payout must not cancel the live regeneration of the spent water.
    body := pg_get_functiondef('game_apply_terrain_tool_transform(uuid,numeric,uuid,uuid,bytea,uuid,uuid,bytea,text,bytea,bigint,bigint,bigint,bigint,bigint[],bigint[])'::regprocedure);
    anchor := 'UPDATE game_terrain_tool_transforms SET state_item_id=p_after_item_id,';
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
        RAISE EXCEPTION 'unexpected terrain CAS write';
    END IF;
    body := replace(body,anchor,$new$IF p_before_item_id=12560 AND p_after_item_id=12560 AND cardinality(p_decay_states)=0 THEN
            UPDATE game_terrain_tool_transforms SET object_revision=object_revision+1
            WHERE world_id=p_world_id AND channel_id=p_channel_id AND placement=p_placement AND reset_epoch=p_reset_epoch;
        ELSE
        UPDATE game_terrain_tool_transforms SET state_item_id=p_after_item_id,$new$);
    anchor := $old$decay_step=0, decay_at_unix_ms=CASE WHEN cardinality(p_decay_delays)>0 THEN now_ms+p_decay_delays[1] END
            WHERE world_id=p_world_id AND channel_id=p_channel_id AND placement=p_placement AND reset_epoch=p_reset_epoch;$old$;
    IF (length(body)-length(replace(body,anchor,'')))/length(anchor)<>1 THEN
        RAISE EXCEPTION 'unexpected terrain CAS decay write';
    END IF;
    EXECUTE replace(body,anchor,anchor || $new$
        END IF;$new$);
END $migration$;
