-- Crystal data/libs/systems/blessing.lua:188-207: a blessing charm grants its blessing.
-- The grant is admitted only beside the consume receipt of that charm in the same transaction.
DO $migration$ DECLARE body TEXT; BEGIN
    SELECT pg_get_functiondef('game_character_blessing_purchase_guard()'::regprocedure) INTO STRICT body;
    IF strpos(body,'    IF NOT EXISTS')=0 THEN RAISE EXCEPTION 'missing blessing grant guard'; END IF;
    EXECUTE replace(body,'    IF NOT EXISTS',$guard$
    IF EXISTS (SELECT 1 FROM public.game_item_consume_transform_records r
        WHERE r.event_id::text=NEW.provenance AND r.character_id=NEW.character_id
          AND r.created_xact_id=pg_current_xact_id()
          AND r.consume_source AND r.source_count=1
          AND r.effects->>'blessing'=NEW.blessing_key
          AND (r.before_item->>'definition_production_key',NEW.blessing_key) IN (VALUES
              ('oteryn:item.tibia.i10341','oteryn:blessing.the_spark_of_the_phoenix'),
              ('oteryn:item.tibia.i10342','oteryn:blessing.the_embrace_of_tibia'),
              ('oteryn:item.tibia.i10343','oteryn:blessing.the_spiritual_shielding'),
              ('oteryn:item.tibia.i10344','oteryn:blessing.the_fire_of_the_suns'),
              ('oteryn:item.tibia.i10345','oteryn:blessing.the_wisdom_of_solitude'),
              ('oteryn:item.tibia.i25360','oteryn:blessing.heart_of_the_mountain'),
              ('oteryn:item.tibia.i25361','oteryn:blessing.blood_of_the_mountain'))) THEN
        RETURN NULL;
    END IF;
    IF NOT EXISTS$guard$);
END $migration$;
