-- A terminal refusal and its exact initial envelope are inseparable. An operation
-- cannot acquire an effect after a refusal, including after envelope replacement.
CREATE TABLE IF NOT EXISTS game_store_prey_no_grants (
    operation_id UUID PRIMARY KEY REFERENCES game_store_prey_operations(operation_id),
    created_xact_id XID8 NOT NULL DEFAULT pg_current_xact_id()
);

REVOKE ALL ON game_store_prey_no_grants FROM PUBLIC;
GRANT SELECT, INSERT ON game_store_prey_no_grants TO oteryn_game_runtime;
GRANT SELECT ON game_store_prey_no_grants TO oteryn_game_control;

DROP TRIGGER IF EXISTS store_prey_no_grant_immutable ON game_store_prey_no_grants;
CREATE TRIGGER store_prey_no_grant_immutable BEFORE UPDATE OR DELETE ON game_store_prey_no_grants
    FOR EACH ROW EXECUTE FUNCTION game_store_prey_history_guard();
DROP TRIGGER IF EXISTS store_prey_no_grant_no_truncate ON game_store_prey_no_grants;
CREATE TRIGGER store_prey_no_grant_no_truncate BEFORE TRUNCATE ON game_store_prey_no_grants
    EXECUTE FUNCTION game_character_reject_truncate();

CREATE OR REPLACE FUNCTION game_store_prey_no_grant_proof() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM public.game_store_prey_operations o
        WHERE o.operation_id=NEW.operation_id AND o.result_code<>'STORE_OK'
            AND o.created_xact_id=NEW.created_xact_id AND o.created_xact_id=pg_current_xact_id()
    ) THEN
        RAISE EXCEPTION 'Store no-grant requires its atomic refusal decision' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_store_prey_no_grant_proof() FROM PUBLIC;
DROP TRIGGER IF EXISTS store_prey_no_grant_proven ON game_store_prey_no_grants;
CREATE CONSTRAINT TRIGGER store_prey_no_grant_proven AFTER INSERT ON game_store_prey_no_grants
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_store_prey_no_grant_proof();

CREATE OR REPLACE FUNCTION game_store_prey_decision_proof() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
DECLARE
    slot BOOLEAN;
    wildcard BOOLEAN;
    refused BOOLEAN;
BEGIN
    SELECT EXISTS (
        SELECT 1 FROM public.game_account_prey_unlocks u WHERE u.store_operation_id=NEW.operation_id
            AND u.account_id=NEW.account_id AND u.world_id=NEW.world_id
            AND u.claiming_character_id=NEW.character_id AND u.target=3
    ) INTO slot;
    SELECT EXISTS (
        SELECT 1 FROM public.game_account_prey_wildcard_entries e WHERE e.claim_id=NEW.operation_id
            AND e.kind='STORE' AND e.account_id=NEW.account_id AND e.world_id=NEW.world_id
            AND e.credited=NEW.quantity
    ) INTO wildcard;
    SELECT EXISTS (
        SELECT 1 FROM public.game_store_prey_no_grants g WHERE g.operation_id=NEW.operation_id
            AND g.created_xact_id=NEW.created_xact_id
    ) INTO refused;
    IF NOT EXISTS (
        SELECT 1 FROM public.game_store_prey_receipts r WHERE r.operation_id=NEW.operation_id
            AND r.recovery_generation=NEW.recovery_generation
    ) OR (CASE
        WHEN NEW.result_code<>'STORE_OK' THEN NOT refused OR slot OR wildcard
        WHEN NEW.offer_key='store:permanent-prey-slot' THEN refused OR NOT slot OR wildcard
        ELSE refused OR slot OR NOT wildcard
    END) THEN
        RAISE EXCEPTION 'Store decision requires an atomic envelope and exclusive effect or no-grant proof'
            USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_store_prey_decision_proof() FROM PUBLIC;
DROP TRIGGER IF EXISTS store_prey_decision_proven ON game_store_prey_operations;
CREATE CONSTRAINT TRIGGER store_prey_decision_proven AFTER INSERT ON game_store_prey_operations
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_store_prey_decision_proof();
