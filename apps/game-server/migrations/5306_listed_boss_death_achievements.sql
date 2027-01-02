-- Content may list any creature whose death gives its present damagers achievements.
-- The pending death of such a creature (boss 4) keeps the achievements it earned, so a
-- restart with other Content still settles what the players won.
ALTER TABLE game_boss_death_achievement_pending
    DROP CONSTRAINT game_boss_death_achievement_pending_boss_check,
    ADD CONSTRAINT game_boss_death_achievement_pending_boss_check CHECK (boss BETWEEN 1 AND 4),
    ADD COLUMN awards TEXT[],
    ADD CONSTRAINT game_boss_death_achievement_pending_awards_check CHECK (
        (boss = 4) = (awards IS NOT NULL)
        AND (awards IS NULL
             OR (cardinality(awards) BETWEEN 1 AND 8 AND array_position(awards, NULL) IS NULL)));

-- A Character sold after the kill still proves its earning account through the retained
-- roster (3261). Extend that proof to the achievements the listed death itself keeps.
DO $migration$
DECLARE body TEXT;
    anchor CONSTANT TEXT := 'ELSE FALSE END';
BEGIN
    body := pg_get_functiondef('game_account_achievement_request_guard()'::regprocedure);
    IF (length(body) - length(replace(body, anchor, ''))) / length(anchor) <> 1 THEN
        RAISE EXCEPTION 'missing retained boss death proof';
    END IF;
    EXECUTE replace(body, anchor, $proof$WHEN 4 THEN NEW.source_kind='oteryn:boss-death'
                    AND NEW.achievement_key = ANY(p.awards)
                 ELSE FALSE END$proof$);
END $migration$;
