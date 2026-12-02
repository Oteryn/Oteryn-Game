-- Keep World evidence independent of the service transition shapes installed
-- by 2831 and 3562. Use the same progression capture, revision chain and receipt.
CREATE TABLE game_character_world_transfers (
    LIKE game_character_service_changes INCLUDING DEFAULTS,
    from_world_id UUID NOT NULL,
    to_world_id UUID NOT NULL,
    PRIMARY KEY(character_id, new_revision),
    UNIQUE(operation_id),
    FOREIGN KEY(character_id) REFERENCES game_character_roots(character_id),
    FOREIGN KEY(operation_id) REFERENCES game_character_service_receipts(operation_id)
        DEFERRABLE INITIALLY DEFERRED,
    CHECK(operation_id IS NOT NULL AND purpose = 'WORLD_TRANSFER'),
    CHECK(new_revision = old_revision + 1 AND occurred_at > 0),
    CHECK(old_lifecycle = 1 AND new_lifecycle = 1 AND old_name = new_name),
    CHECK(from_world_id <> to_world_id)
);
REVOKE ALL ON game_character_world_transfers FROM PUBLIC;
GRANT SELECT, INSERT ON game_character_world_transfers TO oteryn_game_runtime;
GRANT SELECT ON game_character_world_transfers TO oteryn_game_control;

CREATE TRIGGER game_character_world_transfer_capture BEFORE INSERT ON game_character_world_transfers
    FOR EACH ROW EXECUTE FUNCTION game_character_service_transition_capture();
CREATE TRIGGER game_character_world_transfer_immutable BEFORE UPDATE OR DELETE ON game_character_world_transfers
    FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
CREATE TRIGGER game_character_world_transfer_no_truncate BEFORE TRUNCATE ON game_character_world_transfers
    EXECUTE FUNCTION game_character_reject_truncate();

-- Preserve the existing root and progression paths. The new branches accept
-- only the exact revision and World successor recorded by this transaction.
DO $migration$
DECLARE body TEXT;
BEGIN
    SELECT pg_get_functiondef('game_character_root_revision_guard()'::regprocedure) INTO STRICT body;
    EXECUTE regexp_replace(body, E'\\mBEGIN\\M', $branch$BEGIN
    IF TG_OP = 'UPDATE'
       AND (to_jsonb(NEW) - ARRAY['world_id','character_revision','name_key'])
           = (to_jsonb(OLD) - ARRAY['world_id','character_revision','name_key'])
       AND EXISTS (
           SELECT 1 FROM game_character_world_transfers c
           WHERE c.character_id = OLD.character_id
             AND c.old_revision = OLD.character_revision AND c.new_revision = NEW.character_revision
             AND c.from_world_id = OLD.world_id AND c.to_world_id = NEW.world_id
             AND c.created_xact_id = pg_current_xact_id()
       )
       AND NOT EXISTS (
           SELECT 1 FROM game_durability_reconnect_sessions s
           WHERE s.character_id = OLD.character_id AND s.session_state IN (1,2)
       )
       AND NOT EXISTS (
           SELECT 1 FROM game_durability_admission_character_guards g
           WHERE g.character_id = OLD.character_id AND g.holder_game_session_id IS NOT NULL
       )
       AND NOT EXISTS (
           SELECT 1 FROM game_durability_admission_account_guards g
           WHERE g.account_id = OLD.account_id AND g.presence_character_id = OLD.character_id
       ) THEN
        RETURN NEW;
    END IF;$branch$);

    SELECT pg_get_functiondef('game_character_progression_state_guard()'::regprocedure) INTO STRICT body;
    EXECUTE regexp_replace(body, E'\\mBEGIN\\M', $branch$BEGIN
    IF TG_OP = 'UPDATE'
       AND (to_jsonb(NEW) - 'character_revision') = (to_jsonb(OLD) - 'character_revision')
       AND EXISTS (
           SELECT 1 FROM game_character_world_transfers c
           WHERE c.character_id = OLD.character_id
             AND c.old_revision = OLD.character_revision AND c.new_revision = NEW.character_revision
             AND c.created_xact_id = pg_current_xact_id()
       ) THEN
        RETURN NEW;
    END IF;$branch$);

    SELECT pg_get_functiondef('game_character_service_projection_trigger()'::regprocedure) INTO STRICT body;
    IF position('AND EXISTS(SELECT 1 FROM game_character_service_changes WHERE' IN body) = 0 THEN
        RAISE EXCEPTION 'character service projection capture anchor missing';
    END IF;
    EXECUTE replace(body,
        'AND EXISTS(SELECT 1 FROM game_character_service_changes WHERE character_id=NEW.character_id AND created_xact_id=pg_current_xact_id())',
        $capture$AND EXISTS (
            SELECT 1 FROM game_character_service_changes WHERE character_id=NEW.character_id AND created_xact_id=pg_current_xact_id()
            UNION ALL
            SELECT 1 FROM game_character_world_transfers WHERE character_id=NEW.character_id AND created_xact_id=pg_current_xact_id()
        )$capture$);
END
$migration$;

CREATE TRIGGER game_character_world_transfer_progression AFTER INSERT ON game_character_world_transfers
    FOR EACH ROW EXECUTE FUNCTION game_character_service_transition_progression();

CREATE OR REPLACE VIEW game_character_service_revision_chain WITH(security_invoker=true) AS
    SELECT character_id,old_revision AS original_character_revision,new_revision AS committed_character_revision,
           level_before,level_after,experience_before,experience_after,profile_revision,ruleset_revision,
           content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision
    FROM game_character_service_changes
    UNION ALL
    SELECT character_id,old_revision,new_revision,level_before,level_after,experience_before,experience_after,
           profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,
           declaration_revision,policy_revision,reward_revision
    FROM game_character_world_transfers;

-- A World move and its canonical receipt must describe the same transition.
CREATE FUNCTION game_character_world_transfer_proven() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,public AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM game_character_service_receipts d
        JOIN game_character_roots r ON r.character_id = NEW.character_id
        CROSS JOIN LATERAL (SELECT convert_from(d.intent,'UTF8')::jsonb AS intent,
                                   convert_from(d.receipt,'UTF8')::jsonb AS receipt) wire
        WHERE d.operation_id = NEW.operation_id AND d.result_code = 'CHAR_CMD_OK'
          AND d.created_xact_id = pg_current_xact_id()
          AND d.command = 'TransferCharacterWorld' AND d.decided_at = NEW.occurred_at
          AND (wire.intent->>'character_id')::uuid = NEW.character_id
          AND (wire.intent->>'expected_character_revision')::numeric = NEW.old_revision
          AND (wire.intent->>'expected_from_world_id')::uuid = NEW.from_world_id
          AND (wire.intent->>'target_world_id')::uuid = NEW.to_world_id
          AND (wire.receipt->>'from_world_id')::uuid = NEW.from_world_id
          AND (wire.receipt->>'world_id')::uuid = NEW.to_world_id
          AND wire.receipt->>'outcome' = 'COMMITTED'
          AND (wire.receipt->>'character_id')::uuid = NEW.character_id
          AND (wire.receipt->>'character_revision')::numeric = NEW.new_revision
          AND (wire.receipt->>'account_id')::uuid = r.account_id
          AND (wire.intent->>'account_id')::uuid = r.account_id
          AND r.character_revision = NEW.new_revision AND r.world_id = NEW.to_world_id
          AND r.name = NEW.new_name AND r.lifecycle = NEW.new_lifecycle
    ) THEN
        RAISE EXCEPTION 'World transfer requires its exact committed root and receipt';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_character_world_transfer_proven() FROM PUBLIC;

CREATE CONSTRAINT TRIGGER game_character_world_transfer_proven AFTER INSERT ON game_character_world_transfers
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_character_world_transfer_proven();
