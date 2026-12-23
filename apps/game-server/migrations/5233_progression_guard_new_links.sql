-- The deferred progression guard read every receipt of the Character on every
-- event, three or four events per commit, so one kill cost more the longer its
-- Character had lived. Receipts are never updated, deleted or truncated, each
-- one queues this guard (or moves the progression row to its own revision), and
-- every committed prefix was proven by the commit that wrote it. A chain can
-- therefore only break at the row an event names or later. Start each proof at
-- the row just before that one and keep every rule from there to the tip.

-- The one chain table whose rows could still be truncated.
DROP TRIGGER IF EXISTS game_character_service_change_no_truncate ON game_character_service_changes;
CREATE TRIGGER game_character_service_change_no_truncate
    BEFORE TRUNCATE ON game_character_service_changes
    FOR EACH STATEMENT EXECUTE FUNCTION game_character_reject_truncate();

-- The stance proof wants only the few build receipts that prune a stance.
CREATE INDEX IF NOT EXISTS game_character_build_receipts_stance_change
    ON game_character_build_receipts (character_id, committed_character_revision)
    WHERE stance_before IS DISTINCT FROM stance_after;

DO $$
DECLARE
    body text := pg_get_functiondef('game_character_progression_consistency_guard()'::regprocedure);
    chain_start int;
    chain_end int;
    chain text;
    edit record;
BEGIN
    IF strpos(body, 'v_chain_from') <> 0 THEN
        RETURN;
    END IF;

    -- Every arm of the shared revision chain takes the same lower bound.
    chain_start := strpos(body, 'WITH chain AS (');
    chain_end := strpos(body, 'SELECT 1 FROM chain');
    IF chain_start = 0 OR chain_end < chain_start THEN
        RAISE EXCEPTION 'progression chain guard anchors missing';
    END IF;
    chain := substr(body, chain_start, chain_end - chain_start);
    IF regexp_count(chain, 'WHERE \w\.character_id = v_character\n') <> regexp_count(chain, '\mSELECT\M') THEN
        RAISE EXCEPTION 'progression chain guard has an unknown arm';
    END IF;
    body := overlay(body PLACING regexp_replace(chain, 'WHERE (\w)\.character_id = v_character\n',
        E'WHERE \\1.character_id = v_character AND \\1.committed_character_revision >= v_chain_from\n', 'g')
        FROM chain_start FOR length(chain));

    FOR edit IN SELECT * FROM (VALUES
        ('v_state game_character_progression_state%ROWTYPE;',
            'v_state game_character_progression_state%ROWTYPE;
    v_row JSONB;
    v_event NUMERIC;
    v_race TEXT;
    v_chain_from NUMERIC;
    v_race_from NUMERIC;
    v_build_from NUMERIC;'),
        ('IF (v_state.character_id IS NULL AND NOT EXISTS (',
            '-- The revision this event names. Each proof below starts one row before it.
    v_row := CASE WHEN TG_OP = ''DELETE'' THEN to_jsonb(OLD) ELSE to_jsonb(NEW) END;
    v_event := coalesce(v_row->>''committed_character_revision'', v_row->>''character_revision'',
                        v_root_revision::text)::numeric;
    v_race := v_row->>''race_key'';
    v_chain_from := least(v_event, v_root_revision) - 1;
    -- The entry before this event in the race index, NULL when it belongs to another race.
    -- Compared as one row, so no plan can walk back through the other races instead.
    -- An event without a race has none, and a NULL race would walk every kill receipt.
    IF v_race IS NOT NULL THEN
        v_race_from := (SELECT CASE WHEN p.character_id = v_character AND p.race_key = v_race
                                    THEN p.committed_character_revision END
              FROM (SELECT b.character_id, b.race_key, b.committed_character_revision
                      FROM game_character_bestiary_kill_receipts b
                     WHERE (b.character_id, b.race_key, b.committed_character_revision)
                         < (v_character, v_race, v_event)
                     ORDER BY b.character_id DESC, b.race_key DESC,
                              b.committed_character_revision DESC
                     LIMIT 1) p);
    END IF;
    v_build_from := greatest(0, (SELECT max(u.committed_character_revision)
          FROM game_character_build_receipts u
         WHERE u.character_id = v_character AND u.committed_character_revision < v_event),
        (SELECT max(d.committed_character_revision)
          FROM game_character_death_receipts d
         WHERE d.character_id = v_character AND d.vocation IS NOT NULL
           AND d.committed_character_revision < v_event));

    IF (v_state.character_id IS NULL AND NOT EXISTS ('),
        ('HAVING count(*)::numeric <> v_root_revision - 1',
            'HAVING count(*)::numeric <> v_root_revision + 1 - greatest(v_chain_from, 2)'),
        ('OR count(DISTINCT committed_character_revision)::numeric <> v_root_revision - 1',
            'OR count(DISTINCT committed_character_revision)::numeric
                   <> v_root_revision + 1 - greatest(v_chain_from, 2)'),
        ('(x.original_character_revision <> 1 AND p.committed_character_revision IS NULL)',
            '(x.original_character_revision <> 1 AND p.committed_character_revision IS NULL
                    AND x.committed_character_revision <> v_chain_from)'),
        -- CHARM-2: the race of this event.
        ('WHERE b.character_id = v_character
                WINDOW w AS (PARTITION BY b.race_key',
            'WHERE b.character_id = v_character AND b.race_key = v_race
                   AND b.committed_character_revision >= coalesce(v_race_from, v_event)
                WINDOW w AS (PARTITION BY b.race_key'),
        ('WHERE o.kill_count_before <> o.previous_after',
            'WHERE (o.kill_count_before <> o.previous_after AND (o.position > 1 OR v_race_from IS NULL))'),
        ('SELECT 1 FROM game_character_bestiary_progress r
             WHERE r.character_id = v_character
               AND NOT EXISTS (',
            'SELECT 1 FROM game_character_bestiary_progress r
             WHERE r.character_id = v_character AND r.race_key = v_race
               AND NOT EXISTS ('),
        ('WHERE b.character_id = v_character AND b.race_key = r.race_key)',
            'WHERE b.character_id = v_character AND b.race_key = r.race_key
                       AND b.committed_character_revision >= coalesce(v_race_from, v_event))'),
        -- CHAR-BUILD-1
        ('FROM game_character_build_receipts u WHERE u.character_id = v_character
                UNION ALL
                SELECT d.death_occurrence_id',
            'FROM game_character_build_receipts u WHERE u.character_id = v_character
                   AND u.committed_character_revision >= v_build_from
                UNION ALL
                SELECT d.death_occurrence_id'),
        ('WHERE d.character_id = v_character AND d.vocation IS NOT NULL
            ), ordered AS (',
            'WHERE d.character_id = v_character AND d.vocation IS NOT NULL
                   AND d.committed_character_revision >= v_build_from
            ), ordered AS ('),
        ('WHERE (p.position IS NULL
                    AND (', 'WHERE (p.position IS NULL AND v_build_from = 0
                    AND (')
    ) AS e(old, new) LOOP
        IF (length(body) - length(replace(body, edit.old, ''))) <> length(edit.old) THEN
            RAISE EXCEPTION 'progression chain guard anchor missing: %', edit.old;
        END IF;
        body := replace(body, edit.old, edit.new);
    END LOOP;
    EXECUTE body;
END $$;

-- Reuse one plan per connection: the shared chain has about thirty arms, so
-- planning it for known values costs more than the bounded proof. Every arm has
-- an index on Character and revision; refuse sequential scans, so a plan made
-- while a table was small stays cheap when it grows.
ALTER FUNCTION game_character_progression_consistency_guard()
    SET plan_cache_mode = force_generic_plan
    SET enable_seqscan = off;
