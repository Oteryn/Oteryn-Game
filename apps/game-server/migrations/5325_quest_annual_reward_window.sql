-- A yearly reward (the Dead Explorer's transcript) reads its track under `new_annual_window`: one
-- claim per season, on the UTC days `start` to `end`, both included; a window may pass the end of
-- the year. The writer has the rule (npc_rules/calendar.rs), the receipt guard did not know it
-- and refused every such claim at commit.
DO $annual_window$
DECLARE
    body TEXT := pg_get_functiondef(
        'game_quest_reward_effects_valid(jsonb,text[],bigint[],bigint[])'::regprocedure);
    anchor CONSTANT TEXT := 'WHEN ''elapsed_at_least'', ''elapsed_less_than'' THEN';
BEGIN
    IF (length(body) - length(replace(body, anchor, ''))) / length(anchor) <> 1 THEN
        RAISE EXCEPTION 'Quest reward effect check changed';
    END IF;
    -- pg_get_functiondef keeps the installed search path and privileges.
    EXECUTE replace(body, anchor, $branch$WHEN 'new_annual_window' THEN
                DECLARE
                    v_first INTEGER; v_last INTEGER; v_day INTEGER; v_season INTEGER;
                    v_seen TIMESTAMP; v_date TIMESTAMP := to_timestamp(v_now::double precision) AT TIME ZONE 'UTC';
                BEGIN
                    IF EXISTS(SELECT 1 FROM jsonb_object_keys(v_effect->'from') key WHERE key NOT IN ('kind','start','end'))
                        OR NOT coalesce((v_effect #>> '{from,start}') ~ '^\[([1-9]|1[0-2]), ([1-9]|[12][0-9]|3[01])\]$', false)
                        OR NOT coalesce((v_effect #>> '{from,end}') ~ '^\[([1-9]|1[0-2]), ([1-9]|[12][0-9]|3[01])\]$', false)
                        OR v_effect #>> '{effect,kind}' IS DISTINCT FROM 'set_now'
                        THEN RETURN false; END IF;
                    v_first:=(v_effect #>> '{from,start,0}')::integer*100+(v_effect #>> '{from,start,1}')::integer;
                    v_last:=(v_effect #>> '{from,end,0}')::integer*100+(v_effect #>> '{from,end,1}')::integer;
                    v_day:=extract(month FROM v_date)::integer*100+extract(day FROM v_date)::integer;
                    IF v_first<=v_last THEN v_condition:=v_day BETWEEN v_first AND v_last;
                    ELSE v_condition:=v_day>=v_first OR v_day<=v_last; END IF;
                    IF v_before[v_index]::numeric>=v_now THEN v_condition:=false; END IF;
                    IF v_condition AND v_before[v_index]>0 THEN
                        -- A window that passes the end of the year belongs to the year it began in.
                        v_season:=extract(year FROM v_date)::integer
                            -(v_first>v_last AND v_day<v_first)::integer;
                        v_seen:=to_timestamp(v_before[v_index]::double precision) AT TIME ZONE 'UTC';
                        v_day:=extract(month FROM v_seen)::integer*100+extract(day FROM v_seen)::integer;
                        v_condition:=extract(year FROM v_seen)::integer
                            -(v_first>v_last AND v_day<v_first)::integer < v_season;
                    END IF;
                END;
            $branch$ || anchor);
END $annual_window$;
