-- One player's committed Use can credit every player near it. The credit has its own
-- occurrence namespace and raises quest values only: no XP, completion or item claim.
DO $migration$
DECLARE
    name TEXT;
    prior TEXT;
    arm TEXT := $predicate$(
        cause_kind = 'nearby_use' AND cause_ordinal = 0
        AND get_byte(uuid_send(cause_id), 6) >> 4 = 8
        AND (get_byte(uuid_send(cause_id), 8) & 192) = 128
        AND NOT completes
        AND transition_key LIKE 'oteryn:quest-callback/%'
        AND octet_length(request_binding) = 33 AND get_byte(request_binding, 0) = 1
        AND cardinality(track_keys) >= 1
        AND cardinality(values_before) = cardinality(track_keys)
        AND cardinality(values_after) = cardinality(track_keys)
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
        IF left(prior, 6) <> 'CHECK ' OR strpos(prior, 'monster_step') = 0
            OR strpos(prior, 'nearby_use') <> 0 THEN
            RAISE EXCEPTION 'unexpected prior quest receipt constraint: %', name;
        END IF;
        EXECUTE format('ALTER TABLE game_character_quest_receipts DROP CONSTRAINT %I', name);
        EXECUTE format(
            'ALTER TABLE game_character_quest_receipts ADD CONSTRAINT %I CHECK ((%s OR %s) IS TRUE)',
            name, substr(prior, 7), arm
        );
    END LOOP;
END $migration$;
