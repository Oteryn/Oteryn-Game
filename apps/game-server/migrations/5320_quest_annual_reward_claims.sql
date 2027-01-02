-- A map reward with a repeating clock mints under a claim key of its own per use, because the
-- clock and not the key limits it (the quest writer: StateOperation::advances_reward_clock).
-- The receipt guard knew only the hour clock. A yearly window (the Dead Explorer's transcript,
-- quest-callback/first-dragon-dead-explorer) was expected under the once-only key, so every
-- claim was refused at commit.
DO $annual_claim$
DECLARE
    body TEXT := pg_get_functiondef(
        'game_quest_reward_mint_claim_key(uuid,uuid,numeric,text,jsonb)'::regprocedure);
    hours CONSTANT TEXT := 'operation #>> ''{from,kind}''=''elapsed_at_least''
                AND (operation #>> ''{from,seconds}'')::numeric BETWEEN 1 AND 31622400
                AND';
BEGIN
    IF (length(body) - length(replace(body, hours, ''))) / length(hours) <> 1 THEN
        RAISE EXCEPTION 'Quest reward claim key changed';
    END IF;
    -- pg_get_functiondef keeps the installed search path and privileges.
    EXECUTE replace(body, hours, '(operation #>> ''{from,kind}''=''new_annual_window''
                OR (operation #>> ''{from,kind}''=''elapsed_at_least''
                    AND (operation #>> ''{from,seconds}'')::numeric BETWEEN 1 AND 31622400))
                AND');
END $annual_claim$;
