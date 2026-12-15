-- Installed by the administrator of the disposable qualification database.
-- Runtime roles retain EXECUTE on the market clock and have no access to the
-- private clock table. No offer, deadline or ledger row is seeded or edited.
BEGIN;
CREATE SCHEMA qualification_market_clock;
REVOKE ALL ON SCHEMA qualification_market_clock FROM PUBLIC;
CREATE TABLE qualification_market_clock.offset (
 singleton boolean PRIMARY KEY CHECK (singleton),
 offset_us bigint NOT NULL CHECK (offset_us >= 0)
);
INSERT INTO qualification_market_clock.offset VALUES (true, 0);
CREATE OR REPLACE FUNCTION public.game_market_now_us() RETURNS bigint
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path = pg_catalog AS $$
 SELECT floor(extract(epoch FROM pg_catalog.clock_timestamp()) * 1000000)::bigint + offset_us
 FROM qualification_market_clock.offset WHERE singleton
$$;
CREATE OR REPLACE FUNCTION public.game_market_statement_us() RETURNS bigint
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog AS $$
 SELECT floor(extract(epoch FROM pg_catalog.statement_timestamp()) * 1000000)::bigint + offset_us
 FROM qualification_market_clock.offset WHERE singleton
$$;
COMMIT;
