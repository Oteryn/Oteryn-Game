ALTER TABLE game_world_change_counters DROP CONSTRAINT game_world_change_counters_change_key_check;
ALTER TABLE game_world_change_counters ADD CONSTRAINT game_world_change_counters_change_key_check
 CHECK(change_key IN ('deeplings','demon_wars','fire_from_the_earth','hive_born','nimmersatts_lair','overhunting','poacher_caves','roshamuul','the_fire_feathered_serpent','the_mage_s_tower','their_masters_voice','thornfire'));

-- A bucket craft is admitted only with the exact current terrain receipt.
DO $migration$
DECLARE body TEXT; at INTEGER;
BEGIN
    body := pg_get_functiondef('game_item_craft_admit()'::regprocedure);
    at := regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
    IF at=0 THEN RAISE EXCEPTION 'missing craft admission predecessor'; END IF;
    EXECUTE overlay(body placing E'BEGIN\n'||$arm$
    IF NEW.recipe IN ('oteryn:world-change.thornfire.refill',
                      'oteryn:world-change.thornfire.extinguish',
                      'oteryn:world-change.thornfire.release') THEN
        IF NOT NEW.consume_source OR NEW.ingredient_item_instance_id IS NOT NULL
           OR jsonb_array_length(NEW.outputs)<>1 OR NEW.outputs->0->>'count'<>'1'
           OR NOT EXISTS(
             SELECT 1 FROM game_terrain_tool_receipts r
             JOIN game_world_reset_active a ON a.world_id=r.world_id AND a.reset_epoch=r.reset_epoch
             JOIN game_world_change_days d ON d.world_id=a.world_id AND d.reset_epoch=a.reset_epoch
             JOIN game_terrain_tool_transforms t ON (t.world_id,t.channel_id,t.placement,t.reset_epoch)
                  =(r.world_id,r.channel_id,r.placement,r.reset_epoch)
             WHERE (r.game_session_id,r.command_id)=(NEW.game_session_id,NEW.command_id)
               AND r.created_xact_id=pg_current_xact_id() AND r.intent=NEW.intent
               AND r.character_id=NEW.character_id AND r.world_id=NEW.world_id
               AND r.tool_item_instance_id=NEW.source_item_instance_id
               AND CASE WHEN NEW.recipe='oteryn:world-change.thornfire.refill' THEN
                   d.decision->>'thornfire_stage' IN ('1','2')
                   AND NEW.before_item->>'definition_production_key'='oteryn:item.tibia.i12819'
                   AND r.transformed_item_id=12721
                   AND NEW.outputs->0->>'key'='oteryn:item.tibia.i12722'
                   ELSE d.decision->>'thornfire_stage'='2'
                   AND NEW.before_item->>'definition_production_key'='oteryn:item.tibia.i12722'
                   AND r.transformed_item_id=0
                   AND NEW.outputs->0->>'key'='oteryn:item.tibia.i12819'
                   AND EXISTS(SELECT 1 FROM game_spell_item_temporal_schedules p
                       WHERE p.item_instance_id=NEW.source_item_instance_id
                       AND p.content_digest=t.content_generation
                       AND p.expires_at_unix_ms>NEW.occurred_at)
               END
           )
        THEN RAISE EXCEPTION 'Thornfire craft requires current same-transaction station use' USING ERRCODE='23514'; END IF;
    END IF;
    $arm$ FROM at FOR 5);
END $migration$;

DO $migration$
DECLARE body TEXT; at INTEGER;
BEGIN
    body := pg_get_functiondef('game_spell_item_temporal_schedule_proven()'::regprocedure);
    at := regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
    IF at=0 THEN RAISE EXCEPTION 'missing item timer proof predecessor'; END IF;
    EXECUTE overlay(body placing E'BEGIN\n'||$arm$
    IF EXISTS(
       SELECT 1 FROM game_item_craft_records c
       JOIN game_terrain_tool_receipts r USING(game_session_id,command_id)
       JOIN game_terrain_tool_transforms t ON (t.world_id,t.channel_id,t.placement,t.reset_epoch)
            =(r.world_id,r.channel_id,r.placement,r.reset_epoch)
       JOIN game_item_instances i ON i.item_instance_id=NEW.item_instance_id
       WHERE c.transaction_id=NEW.source_transaction_id
         AND c.recipe='oteryn:world-change.thornfire.refill'
         AND NEW.source_ordinal=1 AND NEW.created_xact_id=c.created_xact_id
         AND (c.outputs->0->>'item')::uuid=NEW.item_instance_id
         AND i.minted_transaction_id=c.transaction_id AND i.world_id=c.world_id
         AND i.quantity=1 AND i.lifecycle=1
         AND (i.definition_family,i.definition_production_key,i.definition_revision_ref)
              =(NEW.definition_family,NEW.definition_production_key,NEW.definition_revision)
         AND NEW.definition_family='Item' AND NEW.definition_production_key='oteryn:item.tibia.i12722'
         AND NEW.duration_millis=3600000 AND NEW.expires_at_unix_ms=c.occurred_at+3600000
         AND (NEW.target_family,NEW.target_production_key,NEW.target_revision)
              =('Item','oteryn:item.tibia.i12819','definition-r1')
         AND NEW.content_digest=t.content_generation
         AND c.outputs->0->'decay'=jsonb_build_object('duration_millis',NEW.duration_millis,
             'target',jsonb_build_object('family',NEW.target_family,'key',NEW.target_production_key,
                                        'revision',NEW.target_revision))
    ) THEN RETURN NULL; END IF;
    $arm$ FROM at FOR 5);
END $migration$;

CREATE FUNCTION game_thornfire_refill_complete() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NOT EXISTS(
        SELECT 1 FROM game_spell_item_temporal_schedules p
        WHERE p.source_transaction_id=NEW.transaction_id AND p.source_ordinal=1
          AND p.item_instance_id=(NEW.outputs->0->>'item')::uuid AND p.created_xact_id=pg_current_xact_id()
    ) THEN RAISE EXCEPTION 'Thornfire refill requires its bucket timer' USING ERRCODE='23514'; END IF;
    RETURN NULL;
END $$;
DO $migration$
BEGIN
    EXECUTE format('ALTER FUNCTION game_thornfire_refill_complete() SET search_path=%I,pg_temp', current_schema());
END $migration$;
REVOKE ALL ON FUNCTION game_thornfire_refill_complete() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER game_thornfire_refill_complete AFTER INSERT ON game_item_craft_records
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN(NEW.recipe='oteryn:world-change.thornfire.refill')
    EXECUTE FUNCTION game_thornfire_refill_complete();

-- Ordinary custody changes retain the filled bucket's absolute deadline.
DO $migration$
DECLARE body TEXT; before TEXT; after TEXT;
BEGIN
    body := pg_get_functiondef('game_item_loop_line_admit()'::regprocedure);
    before := 'EXISTS (SELECT 1 FROM game_spell_item_temporal_schedules WHERE item_instance_id = NEW.item_instance_id)';
    after := $arm$(EXISTS (SELECT 1 FROM game_spell_item_temporal_schedules WHERE item_instance_id = NEW.item_instance_id)
        AND NOT EXISTS(
          SELECT 1 FROM game_spell_item_temporal_schedules p
          JOIN game_item_craft_records c ON c.transaction_id=p.source_transaction_id
          WHERE p.item_instance_id=NEW.item_instance_id AND c.recipe='oteryn:world-change.thornfire.refill'
            AND p.source_ordinal=1 AND (c.outputs->0->>'item')::uuid=p.item_instance_id
            AND p.definition_production_key='oteryn:item.tibia.i12722'
            AND p.duration_millis=3600000 AND p.target_production_key='oteryn:item.tibia.i12819'
        ))$arm$;
    IF length(body)-length(replace(body,before,''))<>length(before)
    THEN RAISE EXCEPTION 'missing unique absolute timer movement guard'; END IF;
    EXECUTE replace(body,before,after);
END $migration$;
