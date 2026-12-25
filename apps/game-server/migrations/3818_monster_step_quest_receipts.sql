-- A committed creature translation has its own occurrence namespace. It may
-- increment one quest counter per credited Character, with no XP or item claim.
DO $migration$
DECLARE
    name TEXT;
    prior TEXT;
    arm TEXT := $predicate$(
        cause_kind = 'monster_step' AND cause_ordinal = 0
        AND get_byte(uuid_send(cause_id), 6) >> 4 = 8
        AND (get_byte(uuid_send(cause_id), 8) & 192) = 128
        AND NOT completes
        AND octet_length(request_binding) = 33 AND get_byte(request_binding, 0) = 1
        AND cardinality(track_keys) = 1 AND track_keys[1] LIKE 'oteryn:quest-progress/%'
        AND transition_key = replace(track_keys[1], 'oteryn:quest-progress/',
                                     'oteryn:quest-transition/') || '/movement_1'
        AND cardinality(values_before) = 1 AND cardinality(values_after) = 1
        AND values_before[1] >= 0 AND values_after[1]::numeric = values_before[1]::numeric + 1
        AND level_after = level_before AND experience_after = experience_before
    )$predicate$;
BEGIN
    FOREACH name IN ARRAY ARRAY[
        'game_character_quest_receipts_cause_kind_check',
        'game_character_quest_receipt_cause_shape',
        'game_character_quest_receipts_cause_id_check'
    ] LOOP
        SELECT pg_get_constraintdef(oid) INTO STRICT prior FROM pg_constraint
        WHERE conrelid = 'game_character_quest_receipts'::regclass AND conname = name;
        IF left(prior, 6) <> 'CHECK ' OR strpos(prior, 'source-items/remorse') = 0
            OR strpos(prior, 'monster_step') <> 0 THEN
            RAISE EXCEPTION 'unexpected prior quest receipt constraint: %', name;
        END IF;
        EXECUTE format('ALTER TABLE game_character_quest_receipts DROP CONSTRAINT %I', name);
        EXECUTE format(
            'ALTER TABLE game_character_quest_receipts ADD CONSTRAINT %I CHECK ((%s OR %s) IS TRUE)',
            name, substr(prior, 7), arm
        );
    END LOOP;
END $migration$;
