-- Deletion changes CharacterRevision before a World has bound progression.
-- Keep that lifecycle proof separate from service changes with a typed snapshot.
CREATE TABLE IF NOT EXISTS game_character_unbound_deletion_changes (
    character_id uuid NOT NULL REFERENCES game_character_roots,
    old_revision numeric(20,0) NOT NULL CHECK (old_revision >= 1),
    new_revision numeric(20,0) NOT NULL CHECK (new_revision = old_revision + 1),
    operation_id uuid REFERENCES game_character_service_receipts DEFERRABLE INITIALLY DEFERRED,
    purpose text NOT NULL,
    old_name text NOT NULL,
    new_name text NOT NULL CHECK (old_name = new_name),
    old_lifecycle smallint NOT NULL,
    new_lifecycle smallint NOT NULL,
    occurred_at bigint NOT NULL CHECK (occurred_at > 0),
    created_xact_id xid8 NOT NULL DEFAULT pg_current_xact_id(),
    -- The shared receipt trigger distinguishes Store and sex-change receipts.
    store_purchase_request_id uuid GENERATED ALWAYS AS (NULL::uuid) STORED,
    new_sex smallint GENERATED ALWAYS AS (NULL::smallint) STORED,
    PRIMARY KEY (character_id, new_revision),
    CHECK ((purpose = 'FINALIZE') = (operation_id IS NULL)),
    CHECK ((purpose, old_lifecycle, new_lifecycle) IN
           (('SCHEDULE', 1, 3), ('CANCEL', 3, 1), ('FINALIZE', 3, 4)))
);
CREATE INDEX IF NOT EXISTS game_character_unbound_deletion_operation
    ON game_character_unbound_deletion_changes(operation_id);
DROP TRIGGER IF EXISTS game_character_unbound_deletion_proven ON game_character_unbound_deletion_changes;
CREATE CONSTRAINT TRIGGER game_character_unbound_deletion_proven
    AFTER INSERT ON game_character_unbound_deletion_changes DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION game_character_service_change_proven();
DROP TRIGGER IF EXISTS game_character_unbound_deletion_immutable ON game_character_unbound_deletion_changes;
CREATE TRIGGER game_character_unbound_deletion_immutable
    BEFORE UPDATE OR DELETE ON game_character_unbound_deletion_changes
    FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
DROP TRIGGER IF EXISTS game_character_unbound_deletion_no_truncate ON game_character_unbound_deletion_changes;
CREATE TRIGGER game_character_unbound_deletion_no_truncate
    BEFORE TRUNCATE ON game_character_unbound_deletion_changes
    EXECUTE FUNCTION game_character_reject_truncate();

CREATE OR REPLACE FUNCTION game_character_capture_unbound_deletion() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    revision numeric;
BEGIN
    SELECT character_revision INTO STRICT revision FROM game_character_roots
     WHERE character_id = NEW.character_id FOR UPDATE;
    IF EXISTS (SELECT FROM game_character_progression_state WHERE character_id = NEW.character_id) THEN
        RETURN NEW;
    END IF;
    IF NEW.old_revision IS DISTINCT FROM revision OR
       (revision <> 1 AND NOT EXISTS (
           SELECT FROM game_character_unbound_deletion_changes
            WHERE character_id = NEW.character_id AND new_revision = revision
       )) OR NEW.staff_operation_id IS NOT NULL OR NEW.staff_grant_revision IS NOT NULL
       OR NEW.store_purchase_request_id IS NOT NULL OR NEW.old_sex IS NOT NULL OR NEW.new_sex IS NOT NULL THEN
        RAISE EXCEPTION 'invalid deletion transition before progression binding' USING ERRCODE = '23514';
    END IF;
    INSERT INTO game_character_unbound_deletion_changes
        (character_id, old_revision, new_revision, operation_id, purpose, old_name, new_name,
         old_lifecycle, new_lifecycle, occurred_at)
    VALUES (NEW.character_id, NEW.old_revision, NEW.new_revision, NEW.operation_id,
            NEW.purpose, NEW.old_name, NEW.new_name, NEW.old_lifecycle, NEW.new_lifecycle, NEW.occurred_at);
    RETURN NULL;
END $$;
-- BEFORE INSERT triggers of the same kind run in name order.
DROP TRIGGER IF EXISTS game_character_service_capture_unbound_deletion ON game_character_service_changes;
CREATE TRIGGER game_character_service_capture_unbound_deletion
    BEFORE INSERT ON game_character_service_changes FOR EACH ROW
    WHEN (NEW.purpose IN ('SCHEDULE', 'CANCEL', 'FINALIZE'))
    EXECUTE FUNCTION game_character_capture_unbound_deletion();

CREATE OR REPLACE VIEW game_character_service_lifecycle_changes WITH (security_invoker = true) AS
    SELECT character_id, old_revision, new_revision, operation_id, purpose, old_name, new_name,
           old_lifecycle, new_lifecycle, occurred_at, created_xact_id, old_sex, new_sex
      FROM game_character_service_changes
    UNION ALL
    SELECT character_id, old_revision, new_revision, operation_id, purpose, old_name, new_name,
           old_lifecycle, new_lifecycle, occurred_at, created_xact_id, NULL::smallint, new_sex
      FROM game_character_unbound_deletion_changes;

REVOKE ALL ON game_character_unbound_deletion_changes, game_character_service_lifecycle_changes FROM PUBLIC;
REVOKE ALL ON FUNCTION game_character_capture_unbound_deletion() FROM PUBLIC;
GRANT SELECT ON game_character_unbound_deletion_changes, game_character_service_lifecycle_changes
    TO oteryn_game_runtime, oteryn_game_control;

DO $$
DECLARE
    target regprocedure;
    body text;
    chain text;
    first_test text := 'IF v_state.character_id IS NULL';
    context_start text := 'c.simulation_revision = v_state.simulation_revision';
    context_end text := 'AND c.reward_revision = v_state.reward_revision)';
BEGIN
    FOREACH target IN ARRAY ARRAY[
        'game_character_root_revision_guard()'::regprocedure,
        'game_character_service_projection_trigger()'::regprocedure,
        'game_character_service_release_name(text)'::regprocedure,
        'admin_read.character_deletion_status(uuid,uuid,uuid,uuid)'::regprocedure
    ] LOOP
        body := pg_get_functiondef(target);
        IF strpos(body, 'game_character_service_lifecycle_changes') > 0 THEN
            CONTINUE;
        END IF;
        IF strpos(body, 'game_character_service_changes') = 0 THEN
            RAISE EXCEPTION 'service change reference missing in %', target;
        END IF;
        EXECUTE replace(body, 'game_character_service_changes', 'game_character_service_lifecycle_changes');
    END LOOP;

    -- Only the starting level, XP and root interpretation exist before binding.
    chain := pg_get_viewdef('game_character_service_revision_chain'::regclass);
    IF strpos(chain, 'game_character_unbound_deletion_changes') = 0 THEN
        EXECUTE 'CREATE OR REPLACE VIEW game_character_service_revision_chain WITH (security_invoker = true) AS '
        || rtrim(chain, E';\n ')
        || ' UNION ALL SELECT d.character_id, d.old_revision, d.new_revision,
                 1::bigint, 1::bigint, 0::bigint, 0::bigint,
                 r.profile_revision, r.ruleset_revision, r.content_revision,
                 NULL::text, NULL::text, NULL::text, NULL::text, NULL::text
               FROM game_character_unbound_deletion_changes d JOIN game_character_roots r USING (character_id)';
    END IF;

    body := pg_get_functiondef('game_character_progression_consistency_guard()'::regprocedure);
    IF strpos(body, 'game_character_unbound_deletion_changes') > 0 THEN
        RETURN;
    END IF;
    IF strpos(body, first_test) = 0 OR strpos(body, context_start) = 0 OR strpos(body, context_end) = 0 THEN
        RAISE EXCEPTION 'progression chain guard anchors missing';
    END IF;
    -- Keep the existing chain length, continuity, and other domain proofs.
    body := replace(body, first_test, 'IF (v_state.character_id IS NULL AND NOT EXISTS (
        SELECT FROM game_character_unbound_deletion_changes
         WHERE character_id = v_character AND new_revision = v_root_revision))');
    body := replace(body, 'c.level_after = v_state.level', 'c.level_after = coalesce(v_state.level, 1)');
    body := replace(body, 'c.experience_after = v_state.total_experience', 'c.experience_after = coalesce(v_state.total_experience, 0)');
    body := replace(body, 'c.profile_revision = v_state.profile_revision', 'c.profile_revision = coalesce(v_state.profile_revision, c.profile_revision)');
    body := replace(body, 'c.ruleset_revision = v_state.ruleset_revision', 'c.ruleset_revision = coalesce(v_state.ruleset_revision, c.ruleset_revision)');
    body := replace(body, 'c.content_revision = v_state.content_revision', 'c.content_revision = coalesce(v_state.content_revision, c.content_revision)');
    body := replace(body, 'AND ' || context_start, 'AND (EXISTS (
        SELECT FROM game_character_unbound_deletion_changes
         WHERE character_id = v_character AND new_revision = c.committed_character_revision
    ) OR (' || context_start);
    EXECUTE replace(body, context_end, context_end || '))');
END $$;
