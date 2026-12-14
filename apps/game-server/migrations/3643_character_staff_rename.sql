-- Staff correction grants are installed by Game control for the selected
-- environment. An empty roster disables the operation at the Character owner.
CREATE TABLE game_character_staff_rename_grants (
    signer_key_id text NOT NULL,
    admin_id text NOT NULL,
    world_id uuid NOT NULL,
    public_key bytea NOT NULL CHECK (octet_length(public_key) = 32),
    authority_revision uuid NOT NULL DEFAULT uuidv7(),
    not_before timestamptz NOT NULL,
    not_after timestamptz NOT NULL CHECK (not_after > not_before),
    PRIMARY KEY (signer_key_id, admin_id, world_id)
);
REVOKE ALL ON game_character_staff_rename_grants FROM PUBLIC;
GRANT SELECT, INSERT, DELETE ON game_character_staff_rename_grants TO oteryn_game_control;

CREATE FUNCTION game_staff_rename_lock_grant(p_key_id text, p_actor text, p_world uuid)
RETURNS TABLE(public_key bytea, authority_revision text, not_after timestamptz)
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path = pg_catalog, public AS $$
    SELECT g.public_key, g.authority_revision::text, g.not_after
    FROM public.game_character_staff_rename_grants g
    WHERE (g.signer_key_id, g.admin_id, g.world_id) = (p_key_id, p_actor, p_world)
      AND clock_timestamp() >= g.not_before AND clock_timestamp() < g.not_after
    FOR SHARE
$$;
REVOKE ALL ON FUNCTION game_staff_rename_lock_grant(text, text, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_staff_rename_lock_grant(text, text, uuid) TO oteryn_game_runtime;

CREATE FUNCTION game_staff_rename_lock_namelock(p_stream uuid, p_revision bigint, p_account uuid, p_character uuid)
RETURNS boolean
LANGUAGE sql VOLATILE SECURITY DEFINER SET search_path = pg_catalog, public AS $$
    SELECT EXISTS (
        SELECT 1 FROM public.game_account_sanction_projections p
        WHERE p.sanction_stream_id = p_stream AND p.decision_revision = p_revision
          AND p.account_id = p_account AND p.character_id = p_character AND p.kind = 5
          AND NOT p.revoked AND p.starts_at_ms <= extract(epoch FROM clock_timestamp()) * 1000
        FOR SHARE
    )
$$;
REVOKE ALL ON FUNCTION game_staff_rename_lock_namelock(uuid, bigint, uuid, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_staff_rename_lock_namelock(uuid, bigint, uuid, uuid) TO oteryn_game_runtime;

GRANT SELECT (account_id, character_id, projection_epoch, projection_revision)
    ON game_character_service_outbox TO oteryn_game_runtime;

CREATE INDEX admin_staff_rename_preview_digest ON admin_node_receipts ((receipt #>> '{preview,digest}'))
    WHERE receipt #>> '{result,operation}' = 'character.rename.staff' AND receipt->'preview' <> 'null'::jsonb;

-- Carry staff corrections through the same progression and name-history chain.
-- The three receipt authorities stay mutually exclusive.
ALTER TABLE game_character_service_changes
    DROP CONSTRAINT game_character_service_change_authority,
    ADD COLUMN staff_operation_id uuid UNIQUE REFERENCES admin_node_receipts(operation_id) DEFERRABLE INITIALLY DEFERRED,
    ADD COLUMN staff_grant_revision uuid,
    ADD CONSTRAINT game_character_service_change_authority CHECK (
        (staff_operation_id IS NULL AND staff_grant_revision IS NULL AND (
            (store_purchase_request_id IS NULL AND (purpose='FINALIZE')=(operation_id IS NULL))
            OR (store_purchase_request_id IS NOT NULL AND operation_id IS NULL AND purpose IN ('RENAME','SEX_CHANGE'))
        ))
        OR (staff_operation_id IS NOT NULL AND staff_grant_revision IS NOT NULL AND purpose='RENAME'
            AND store_purchase_request_id IS NULL AND operation_id IS NULL)
    );

DROP TRIGGER game_character_service_change_proven ON game_character_service_changes;
CREATE CONSTRAINT TRIGGER game_character_service_change_proven
    AFTER INSERT ON game_character_service_changes DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW WHEN (NEW.staff_operation_id IS NULL)
    EXECUTE FUNCTION game_character_service_change_proven();

CREATE FUNCTION game_character_staff_rename_change_proven() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM public.admin_node_receipts r
        JOIN public.admin_command_ledger l ON l.ledger_id = (r.receipt->>'ledger_id')::uuid
        JOIN public.game_character_roots c ON c.character_id = NEW.character_id
        CROSS JOIN LATERAL (SELECT convert_from(l.canonical_request, 'UTF8')::jsonb AS request) intent
        WHERE r.operation_id = NEW.staff_operation_id AND r.xmin = NEW.xmin AND l.xmin = NEW.xmin
          AND l.admin_operation_id = r.operation_id AND l.request_id = r.request_id
          AND l.operation = 'character.rename.staff' AND l.operation_version = 1 AND l.status = 'succeeded'
          AND r.receipt #>> '{result,operation}' = l.operation AND r.receipt->'preview' = 'null'::jsonb
          AND intent.request #>> '{target,character_id}' = NEW.character_id::text
          AND intent.request #>> '{target,account_ref}' = c.account_id::text
          AND intent.request #>> '{target,world_id}' = c.world_id::text
          AND intent.request #>> '{params,expected_character_revision}' = NEW.old_revision::text
          AND intent.request #>> '{params,requested_name}' = NEW.new_name
          AND r.receipt #>> '{result,result,previous_name}' = NEW.old_name
          AND r.receipt #>> '{result,result,name}' = NEW.new_name
          AND r.receipt #>> '{result,result,character_revision}' = NEW.new_revision::text
          AND c.character_revision = NEW.new_revision AND c.name = NEW.new_name AND c.lifecycle = 1
    ) THEN
        RAISE EXCEPTION 'staff rename requires its exact committed receipt and Character successor' USING ERRCODE = '23514';
    END IF;
    RETURN NULL;
END
$$;
REVOKE ALL ON FUNCTION game_character_staff_rename_change_proven() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER game_character_staff_rename_change_proven
    AFTER INSERT ON game_character_service_changes DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW WHEN (NEW.staff_operation_id IS NOT NULL)
    EXECUTE FUNCTION game_character_staff_rename_change_proven();
