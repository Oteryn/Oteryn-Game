-- The forge chance of a scheduled event decides a fusion once, when its operation is reserved.
--
-- Crystal 201189f game.cpp:11213-11220: the base chance of a fusion becomes
-- 50 + forge chance - 100 within 0..100, and the core bonus of 15 comes on top. The reservation
-- stores the chance beside the draws it is compared with, so a retry after the end of the event
-- keeps the outcome. 100 is neutral: without an event, and for every earlier row, the numbers
-- stay as they were.
-- Rollback: a new migration that restores the guard of 3916 and drops the column. Operations
-- that won by an event keep their rows; the guard reads new ones alone.

ALTER TABLE game_forge_reservations
    ADD COLUMN forge_chance INTEGER NOT NULL DEFAULT 100,
    ADD CONSTRAINT game_forge_reservations_forge_chance_check
        CHECK (forge_chance BETWEEN 0 AND 10000);

-- The guard was patched in place by 3890, 3891 and 3916, so its present text is patched as well.
-- CREATE OR REPLACE of the whole definition keeps its settings, owner and grants.
DO $migration$
DECLARE
    definition TEXT := pg_get_functiondef('game_forge_transition_proven()'::regprocedure);
    old_text CONSTANT TEXT := 'succeeded:=r.success_roll<50+15*boost::int;';
BEGIN
    IF strpos(definition, old_text) = 0 THEN
        RAISE EXCEPTION 'Forge transition guard is missing its expected fusion chance';
    END IF;
    EXECUTE replace(definition, old_text,
        'succeeded:=r.success_roll<least(greatest(least(greatest(50+r.forge_chance-100,0),100)'
        || '+15*boost::int,1),100);');
END;
$migration$;
