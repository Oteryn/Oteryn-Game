-- The Pale Worm leaves its corpse without a reward owner (paleWormDeath), like the creatures
-- of 2735, but the accepted descriptors did not name it. COMMIT refused every such corpse,
-- and the corpse that could not commit held back the later source deaths of its Channel.
DO $migration$
DECLARE body TEXT; edit RECORD;
BEGIN
    body:=pg_get_functiondef('game_source_corpse_descriptor_valid(jsonb,text)'::regprocedure);
    IF strpos(body,'oteryn:creature.the_pale_worm')=0 THEN
        FOR edit IN SELECT * FROM (VALUES
            ($old$   WHEN 'oteryn:creature.poor_soul' THEN 'oteryn:item.tibia.i33891'$old$,
             $new$   WHEN 'oteryn:creature.the_pale_worm' THEN 'oteryn:item.tibia.i32702'
   WHEN 'oteryn:creature.poor_soul' THEN 'oteryn:item.tibia.i33891'$new$),
            ($old$   ELSE '[]'::jsonb END$old$,
             $new$   WHEN 'oteryn:creature.the_pale_worm' THEN '[{"registration_index":0,"name":"paleWormDeath","source_path":"data-global/scripts/quests/feaster_of_souls/creaturescripts_pale_worm_death.lua","source_sha256":"3e4946ec861f3476c843976b296f51068923891454a75f63708c6f9b53c550a1"}]'::jsonb
   ELSE '[]'::jsonb END$new$)
        ) v(old,new) LOOP
            IF (length(body)-length(replace(body,edit.old,'')))/length(edit.old)<>1 THEN
                RAISE EXCEPTION 'source corpse descriptors changed: %',edit.old;
            END IF;
            body:=replace(body,edit.old,edit.new);
        END LOOP;
        EXECUTE body;
    END IF;
END $migration$;
