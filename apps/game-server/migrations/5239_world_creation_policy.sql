-- Whether a World takes the vocation at character creation (REQUIRED: create 2, bootstrap 4) or
-- only in the game (FORBIDDEN: create 3, bootstrap 5). Every World starts REQUIRED. Contract:
-- docs/contracts/OTERYN_GAME_CHARACTER_VOCATIONLESS_CREATION_V1_PROPOSAL.md, section 4.
CREATE TABLE game_world_creation_policies (
    world_id UUID PRIMARY KEY CHECK (game_node_is_uuid_v7(world_id)),
    vocation_at_creation TEXT NOT NULL DEFAULT 'REQUIRED'
        CHECK (vocation_at_creation IN ('REQUIRED','FORBIDDEN')),
    policy_revision NUMERIC(20,0) NOT NULL DEFAULT 1
        CHECK (policy_revision BETWEEN 1 AND 18446744073709551615)
);

CREATE FUNCTION game_world_creation_policy_guard() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP <> 'UPDATE' THEN
        RAISE EXCEPTION 'a World creation policy is never removed' USING ERRCODE='23514';
    END IF;
    IF NEW.world_id <> OLD.world_id OR NEW.policy_revision <= OLD.policy_revision THEN
        RAISE EXCEPTION 'a World creation policy only moves to a higher revision' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER game_world_creation_policy_guard BEFORE UPDATE OR DELETE ON game_world_creation_policies
    FOR EACH ROW EXECUTE FUNCTION game_world_creation_policy_guard();
CREATE TRIGGER game_world_creation_policy_no_truncate BEFORE TRUNCATE ON game_world_creation_policies
    FOR EACH STATEMENT EXECUTE FUNCTION game_world_creation_policy_guard();

-- The first Channel assignment of a World (scope_kind 1) brings its row, so a decision always has
-- a row to lock and never races with the first FORBIDDEN.
CREATE FUNCTION game_world_creation_policy_seed() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
    INSERT INTO game_world_creation_policies(world_id) VALUES (NEW.world_id) ON CONFLICT DO NOTHING;
    RETURN NULL;
END;
$$;
CREATE TRIGGER game_world_creation_policy_seed AFTER INSERT ON game_runtime_scope_assignments
    FOR EACH ROW WHEN (NEW.scope_kind = 1) EXECUTE FUNCTION game_world_creation_policy_seed();
INSERT INTO game_world_creation_policies(world_id)
    SELECT DISTINCT world_id FROM game_runtime_scope_assignments WHERE scope_kind = 1;

-- The deciding transaction's share lock; NULL when the World has no row. FOR SHARE needs a write
-- privilege that the runtime role does not have on the table.
CREATE FUNCTION game_world_creation_policy_lock(p_world UUID) RETURNS TEXT
LANGUAGE sql SECURITY DEFINER AS $$
    SELECT vocation_at_creation FROM game_world_creation_policies WHERE world_id = p_world FOR SHARE
$$;

-- Control role: set the value and return the revision, unchanged when the value already holds.
-- NULL: unknown World, or FORBIDDEN while new characters do not start in Newhaven.
CREATE FUNCTION game_world_set_creation_policy(p_world UUID, p_value TEXT) RETURNS NUMERIC
LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE v_held game_world_creation_policies%ROWTYPE;
BEGIN
    PERFORM pg_advisory_xact_lock_shared(hashtextextended('oteryn:character-interpretation', 0));
    SELECT * INTO v_held FROM game_world_creation_policies WHERE world_id = p_world FOR UPDATE;
    IF NOT FOUND OR (p_value = 'FORBIDDEN' AND 'newhaven-starter-r1' IS DISTINCT FROM (
        SELECT starter_template_revision FROM game_character_interpretations
        ORDER BY interpretation_revision DESC LIMIT 1)) THEN
        RETURN NULL;
    END IF;
    IF v_held.vocation_at_creation = p_value THEN
        RETURN v_held.policy_revision;
    END IF;
    UPDATE game_world_creation_policies
        SET vocation_at_creation = p_value, policy_revision = policy_revision + 1
        WHERE world_id = p_world;
    RETURN v_held.policy_revision + 1;
END;
$$;

-- The reverse order: the starter revision cannot leave Newhaven while a World is FORBIDDEN. The
-- configuring function holds the exclusive form of the lock above.
CREATE FUNCTION game_world_creation_policy_starter_guard() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM game_world_creation_policies WHERE vocation_at_creation = 'FORBIDDEN') THEN
        RAISE EXCEPTION 'a World without a creation vocation needs the Newhaven starter' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER game_world_creation_policy_starter_guard BEFORE INSERT ON game_character_interpretations
    FOR EACH ROW WHEN (NEW.starter_template_revision <> 'newhaven-starter-r1')
    EXECUTE FUNCTION game_world_creation_policy_starter_guard();

-- Runtime role, after Platform reported that it holds p_held: move past it without changing the
-- value (a restored database can be behind). Returns the current revision, NULL for no row.
CREATE FUNCTION game_world_creation_policy_raise(p_world UUID, p_held NUMERIC) RETURNS NUMERIC
LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
    UPDATE game_world_creation_policies SET policy_revision = p_held + 1
        WHERE world_id = p_world AND policy_revision <= p_held;
    RETURN (SELECT policy_revision FROM game_world_creation_policies WHERE world_id = p_world);
END;
$$;

DO $$
DECLARE f TEXT;
BEGIN
    FOREACH f IN ARRAY ARRAY['game_world_creation_policy_guard()','game_world_creation_policy_seed()',
        'game_world_creation_policy_lock(uuid)','game_world_set_creation_policy(uuid,text)',
        'game_world_creation_policy_raise(uuid,numeric)','game_world_creation_policy_starter_guard()'] LOOP
        EXECUTE format('ALTER FUNCTION %s SET search_path=pg_catalog,%I,pg_temp', f, current_schema());
        EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC', f);
    END LOOP;
END;
$$;
REVOKE ALL ON game_world_creation_policies FROM PUBLIC;
GRANT SELECT ON game_world_creation_policies TO oteryn_game_runtime, oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_world_creation_policy_lock(UUID),
    game_world_creation_policy_raise(UUID, NUMERIC) TO oteryn_game_runtime;
GRANT EXECUTE ON FUNCTION game_world_set_creation_policy(UUID, TEXT) TO oteryn_game_control;

-- The contract version of the bootstrap intent. NULL: from before this column or an older binary.
-- Version 5 shares its binding layout with the retired version 3, so the binding alone is no proof.
ALTER TABLE game_character_operation_receipts ADD COLUMN intent_contract_version SMALLINT
    CHECK (intent_contract_version IN (4, 5));
