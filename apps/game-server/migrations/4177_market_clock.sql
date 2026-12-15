-- One database clock for market placement, projections and settlement. The
-- production runtime gets read-only wall time and has no clock-setting input.
CREATE FUNCTION public.game_market_now_us() RETURNS bigint
LANGUAGE sql VOLATILE SET search_path = pg_catalog AS $$
 SELECT floor(extract(epoch FROM pg_catalog.clock_timestamp()) * 1000000)::bigint
$$;
REVOKE ALL ON FUNCTION public.game_market_now_us() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION public.game_market_now_us() TO oteryn_game_runtime, oteryn_game_control;

-- Preserve the deployed writers (including subsequent patches to their
-- bodies). This migration changes only their clock expression.
DO $$
DECLARE fn regprocedure; body text; updated text;
BEGIN
 FOREACH fn IN ARRAY ARRAY[
  'public.game_market_write(uuid,uuid,uuid,numeric,numeric,numeric,uuid,smallint,uuid,text,text,smallint,integer,bigint,boolean,integer,bytea,bytea)'::regprocedure,
  'public.game_market_match(uuid,uuid)'::regprocedure,
  'public.game_market_release(uuid,uuid)'::regprocedure
 ] LOOP
  body := pg_get_functiondef(fn);
  updated := replace(body,
    'now_us:=floor(extract(epoch FROM clock_timestamp())*1000000)::bigint;',
    'now_us:=public.game_market_now_us();');
  IF updated = body THEN
   RAISE EXCEPTION 'expected market clock expression in %', fn;
  END IF;
  EXECUTE updated;
 END LOOP;
END $$;

-- Keep the same instant across a statement, including discovery under SKIP LOCKED.
CREATE FUNCTION public.game_market_statement_us() RETURNS bigint
LANGUAGE sql STABLE SET search_path = pg_catalog AS $$
 SELECT floor(extract(epoch FROM pg_catalog.statement_timestamp()) * 1000000)::bigint
$$;
REVOKE ALL ON FUNCTION public.game_market_statement_us() FROM PUBLIC;
GRANT EXECUTE ON FUNCTION public.game_market_statement_us() TO oteryn_game_runtime, oteryn_game_control;

DO $$
DECLARE body text; updated text;
BEGIN
 body := pg_get_functiondef('public.game_market_lock_job_candidate(uuid,uuid)'::regprocedure);
 updated := replace(body,
   'floor(extract(epoch FROM statement_timestamp())*1000000)::bigint',
   'public.game_market_statement_us()');
 IF updated = body THEN
  RAISE EXCEPTION 'expected market job discovery clock expression';
 END IF;
 EXECUTE updated;
END $$;
