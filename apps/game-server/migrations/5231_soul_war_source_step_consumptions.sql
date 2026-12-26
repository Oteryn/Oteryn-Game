-- 3804 rewrote this CHECK for native kill outfits and dropped the two Ground arms of
-- 2731 (Spite) and 2732 (Remorse): every source STEP of these two Items was refused.
-- Keep the 3804 rule and restore exactly those two arms. The admission and completion
-- guards still name both source steps, so only the CHECK changes.
DO $migration$
DECLARE prior TEXT;
BEGIN
    SELECT pg_get_constraintdef(oid) INTO STRICT prior FROM pg_constraint
        WHERE conrelid='game_quest_callback_consumptions'::regclass
            AND conname='game_quest_callback_consumptions_cause_ordinal_check';
    IF left(prior,6)<>'CHECK ' OR strpos(prior,'''equipment''')=0
        OR strpos(prior,'transition_key')<>0 THEN
        RAISE EXCEPTION 'unexpected prior Quest consumption ordinal constraint';
    END IF;
END $migration$;

ALTER TABLE game_quest_callback_consumptions
    DROP CONSTRAINT game_quest_callback_consumptions_cause_ordinal_check,
    ADD CONSTRAINT game_quest_callback_consumptions_cause_ordinal_check CHECK ((
        cause_ordinal BETWEEN 1 AND 18446744073709551615
        OR (cause_ordinal=0 AND location_kind='equipment')
        OR (cause_ordinal=0
            AND transition_key IN ('oteryn:quest-transition/soul-war/source-items/spite-fire',
                'oteryn:quest-transition/soul-war/source-items/remorse')
            AND get_byte(uuid_send(cause_id),6)>>4=8
            AND (get_byte(uuid_send(cause_id),8)&192)=128
            AND location_kind='ground' AND replacement IS NULL AND quantity=1)) IS TRUE);
