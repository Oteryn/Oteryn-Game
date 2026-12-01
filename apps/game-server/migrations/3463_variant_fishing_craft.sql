-- Allow a bait debit without a mint only when the matching terrain transaction
-- spent an admitted fishing station. Keep the existing craft and tool guards.
DO $migration$
DECLARE previous TEXT; body TEXT; begin_at INT; arm TEXT;
BEGIN
    SELECT pg_get_expr(conbin, conrelid) INTO STRICT previous FROM pg_constraint
        WHERE conrelid='game_item_craft_records'::regclass
          AND conname='game_item_craft_records_outputs_check';
    ALTER TABLE game_item_craft_records DROP CONSTRAINT game_item_craft_records_outputs_check;
    EXECUTE format(
        'ALTER TABLE game_item_craft_records ADD CONSTRAINT game_item_craft_records_outputs_check CHECK ((%s) OR (outputs=''[]''::jsonb AND consume_source AND recipe=''oteryn:gathering.crystal'' AND before_item->>''definition_production_key''=''oteryn:item.tibia.i3492''))',
        previous
    );
    body := pg_get_functiondef('game_item_craft_admit()'::regprocedure);
    begin_at := regexp_instr(body, E'\\mBEGIN\\M', 1, 1, 0, 'i');
    IF begin_at=0 THEN RAISE EXCEPTION 'unexpected craft admission body'; END IF;
    arm := $arm$
    IF NEW.recipe='oteryn:gathering.crystal' AND NEW.consume_source AND NEW.outputs='[]'::jsonb
       AND NOT EXISTS (
          SELECT 1 FROM game_terrain_tool_receipts r
          LEFT JOIN game_terrain_tool_transforms t ON (t.world_id,t.channel_id,t.placement,t.reset_epoch)
              =(r.world_id,r.channel_id,r.placement,r.reset_epoch)
          WHERE r.game_session_id=NEW.game_session_id AND r.command_id=NEW.command_id
            AND r.character_id=NEW.character_id AND r.world_id=NEW.world_id AND r.intent=NEW.intent
            AND r.created_xact_id=pg_current_xact_id()
            AND (r.transformed_item_id IN (12558,12559,12560)
                 OR (r.transformed_item_id=13988 AND t.state_item_id=13988
                     AND t.decay_states=ARRAY[13989]::bigint[]
                     AND t.decay_delays=ARRAY[1200000]::bigint[]))
       )
    THEN RAISE EXCEPTION 'empty fishing yield requires its spent-water receipt' USING ERRCODE='23514'; END IF;
$arm$;
    EXECUTE overlay(body placing E'BEGIN\n'||arm from begin_at for 5);
END $migration$;
