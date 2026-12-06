-- ADM-01 §12.1. Start coverage at installation, with no receipt backfill.
CREATE TABLE IF NOT EXISTS game_gold_movement_coverage (
    source text PRIMARY KEY CHECK (source <> ''),
    coverage_start timestamptz NOT NULL
);

CREATE TABLE IF NOT EXISTS game_gold_movements (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    world_id uuid NOT NULL,
    occurred_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    source text NOT NULL REFERENCES game_gold_movement_coverage(source),
    direction text NOT NULL CHECK (direction IN ('SOURCE', 'SINK', 'TRANSFER_IN', 'TRANSFER_OUT')),
    operation_id uuid NOT NULL,
    character_id uuid NOT NULL REFERENCES game_character_roots(character_id),
    account_id uuid NOT NULL REFERENCES game_character_account_guards(account_id),
    total_gold_units bigint NOT NULL CHECK (total_gold_units > 0),
    bank_debit_gold_units bigint NOT NULL CHECK (bank_debit_gold_units BETWEEN 0 AND total_gold_units),
    UNIQUE (source, operation_id, character_id, direction)
);

CREATE INDEX IF NOT EXISTS game_gold_movements_world_page
    ON game_gold_movements (world_id, occurred_at, id);
CREATE INDEX IF NOT EXISTS game_gold_movements_world_source_page
    ON game_gold_movements (world_id, source, occurred_at, id);
CREATE INDEX IF NOT EXISTS game_gold_movements_character
    ON game_gold_movements (character_id);
CREATE INDEX IF NOT EXISTS game_gold_movements_account
    ON game_gold_movements (account_id);

REVOKE ALL ON game_gold_movements, game_gold_movement_coverage FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_gold_movements TO oteryn_game_runtime;
GRANT SELECT ON game_gold_movement_coverage TO oteryn_game_runtime;
GRANT SELECT ON game_gold_movements, game_gold_movement_coverage TO oteryn_game_control;

CREATE OR REPLACE FUNCTION game_gold_movement_immutable() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    RAISE EXCEPTION 'Gold movement history is immutable' USING ERRCODE = '23514';
END;
$$;
REVOKE ALL ON FUNCTION game_gold_movement_immutable() FROM PUBLIC;

CREATE OR REPLACE TRIGGER game_gold_movements_immutable
    BEFORE UPDATE OR DELETE OR TRUNCATE ON game_gold_movements
    FOR EACH STATEMENT EXECUTE FUNCTION game_gold_movement_immutable();
CREATE OR REPLACE TRIGGER game_gold_movement_coverage_immutable
    BEFORE UPDATE OR DELETE OR TRUNCATE ON game_gold_movement_coverage
    FOR EACH STATEMENT EXECUTE FUNCTION game_gold_movement_immutable();

-- The receipt triggers share the effect's transaction, including deferred validation.
-- occurred_at records when the database observed the new receipt, so a replay or an
-- application clock predating activation cannot create pre-coverage history.
CREATE OR REPLACE FUNCTION game_gold_movement_item_fee() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    payer uuid;
BEGIN
    SELECT account_id INTO STRICT payer FROM game_character_roots
    WHERE character_id = NEW.character_id AND world_id = NEW.world_id;
    INSERT INTO game_gold_movements
        (world_id, source, direction, operation_id, character_id, account_id,
         total_gold_units, bank_debit_gold_units)
    VALUES (NEW.world_id, 'FEE', 'SINK', NEW.transaction_id, NEW.character_id, payer,
            NEW.burned_gold_units - NEW.change_gold_units + NEW.bank_debit_gold_units,
            NEW.bank_debit_gold_units)
    ON CONFLICT (source, operation_id, character_id, direction) DO NOTHING;
    RETURN NULL;
END;
$$;
REVOKE ALL ON FUNCTION game_gold_movement_item_fee() FROM PUBLIC;

CREATE OR REPLACE TRIGGER game_gold_movement_item_fee
    AFTER INSERT ON game_item_fee_burns FOR EACH ROW
    WHEN (NEW.cause_kind <> 6) -- Market offer fees belong to the settlement writer.
    EXECUTE FUNCTION game_gold_movement_item_fee();

CREATE OR REPLACE FUNCTION game_gold_movement_npc_trade() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    trader uuid;
BEGIN
    SELECT account_id INTO STRICT trader FROM game_character_roots
    WHERE character_id = NEW.character_id AND world_id = NEW.world_id;
    INSERT INTO game_gold_movements
        (world_id, source, direction, operation_id, character_id, account_id,
         total_gold_units, bank_debit_gold_units)
    VALUES (NEW.world_id, 'NPC_TRADE', CASE NEW.side WHEN 1 THEN 'SINK' ELSE 'SOURCE' END,
            NEW.transaction_id, NEW.character_id, trader, NEW.total_gold_units,
            NEW.bank_debit_gold_units)
    ON CONFLICT (source, operation_id, character_id, direction) DO NOTHING;
    RETURN NULL;
END;
$$;
REVOKE ALL ON FUNCTION game_gold_movement_npc_trade() FROM PUBLIC;

CREATE OR REPLACE TRIGGER game_gold_movement_npc_trade
    AFTER INSERT ON game_npc_trades FOR EACH ROW
    WHEN (NEW.side IN (1, 2) AND NEW.total_gold_units > 0)
    EXECUTE FUNCTION game_gold_movement_npc_trade();

CREATE OR REPLACE FUNCTION game_gold_movement_market_fee() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    INSERT INTO game_gold_movements
        (world_id, source, direction, operation_id, character_id, account_id,
         total_gold_units, bank_debit_gold_units)
    VALUES (NEW.world_id, 'MARKET', 'SINK', NEW.transaction_id, NEW.actor, NEW.account_id,
            NEW.fee, NEW.fee)
    ON CONFLICT (source, operation_id, character_id, direction) DO NOTHING;
    RETURN NULL;
END;
$$;
REVOKE ALL ON FUNCTION game_gold_movement_market_fee() FROM PUBLIC;

CREATE OR REPLACE TRIGGER game_gold_movement_market_fee
    AFTER INSERT ON game_market_settlements FOR EACH ROW WHEN (NEW.fee > 0)
    EXECUTE FUNCTION game_gold_movement_market_fee();

-- Both command fills and automatic matches write history after the item lines.
-- The item recipient is the buyer even when gold is paid from escrow or held.
CREATE OR REPLACE FUNCTION game_gold_movement_market_fill() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    observed_at timestamptz := clock_timestamp();
BEGIN
    WITH fills AS (
        SELECT s.world_id, h.transaction_id, h.character_id,
               h.amount * h.price AS total_gold_units,
               EXISTS (
                   SELECT 1 FROM game_market_item_lines i
                   WHERE i.transaction_id = h.transaction_id AND i.destination_character = h.character_id
               ) AS buyer,
               s.kind = 2 AND s.escrow_delta = 0 AS pays_from_bank
        FROM new_market_history h
        JOIN game_market_settlements s USING (transaction_id)
        WHERE s.kind IN (2, 5)
    )
    INSERT INTO game_gold_movements
        (world_id, occurred_at, source, direction, operation_id, character_id, account_id,
         total_gold_units, bank_debit_gold_units)
    SELECT f.world_id, observed_at, 'MARKET',
           CASE WHEN f.buyer THEN 'TRANSFER_OUT' ELSE 'TRANSFER_IN' END,
           f.transaction_id, f.character_id,
           (SELECT r.account_id FROM game_character_roots r
            WHERE r.character_id = f.character_id AND r.world_id = f.world_id),
           f.total_gold_units,
           CASE WHEN f.buyer AND f.pays_from_bank THEN f.total_gold_units ELSE 0 END
    FROM fills f
    ON CONFLICT (source, operation_id, character_id, direction) DO NOTHING;
    RETURN NULL;
END;
$$;
REVOKE ALL ON FUNCTION game_gold_movement_market_fill() FROM PUBLIC;

CREATE OR REPLACE TRIGGER game_gold_movement_market_fill
    AFTER INSERT ON game_market_history
    REFERENCING NEW TABLE AS new_market_history
    FOR EACH STATEMENT EXECUTE FUNCTION game_gold_movement_market_fill();

-- All receipt writers are locked by their trigger DDL before publishing coverage.
INSERT INTO game_gold_movement_coverage (source, coverage_start)
VALUES ('FEE', statement_timestamp()),
       ('MARKET', statement_timestamp()),
       ('NPC_TRADE', statement_timestamp())
ON CONFLICT (source) DO NOTHING;

-- Raw export is restricted to control. A null cursor pair starts the export.
CREATE OR REPLACE FUNCTION game_gold_movement_export_page(
    p_world uuid, p_after_at timestamptz, p_after_id bigint, p_limit integer
) RETURNS SETOF game_gold_movements
LANGUAGE sql STABLE SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT m.* FROM game_gold_movements m
    WHERE m.world_id = p_world
      AND (p_after_at IS NULL) = (p_after_id IS NULL)
      AND (m.occurred_at, m.id) >
          (coalesce(p_after_at, '-infinity'::timestamptz), coalesce(p_after_id, 0))
    ORDER BY m.occurred_at, m.id
    LIMIT greatest(0, least(coalesce(p_limit, 0), 1000))
$$;
REVOKE ALL ON FUNCTION game_gold_movement_export_page(uuid, timestamptz, bigint, integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_gold_movement_export_page(uuid, timestamptz, bigint, integer)
    TO oteryn_game_control;

-- The agent receives only aggregation inputs.
CREATE OR REPLACE VIEW admin_read.analytics_gold_movements WITH (security_barrier = true) AS
SELECT world_id, occurred_at, id, source, direction, total_gold_units
FROM public.game_gold_movements;

CREATE OR REPLACE VIEW admin_read.analytics_gold_movement_coverage WITH (security_barrier = true) AS
SELECT source, coverage_start FROM public.game_gold_movement_coverage;

REVOKE ALL ON admin_read.analytics_gold_movements, admin_read.analytics_gold_movement_coverage FROM PUBLIC;
GRANT SELECT ON admin_read.analytics_gold_movements, admin_read.analytics_gold_movement_coverage
    TO oteryn_game_admin_read;
