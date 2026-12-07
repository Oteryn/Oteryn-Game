-- ADM-G10 native roster enrollment and pending grant evidence. A pending row
-- cannot activate native signing rights. The verified roster reload owns that
-- transition. Runtime writes require the ADM effect authorization integration.
CREATE TABLE game_adm_g10_staff_enrollment (
    environment text NOT NULL CHECK (environment ~ '^[A-Za-z0-9_.@-]{1,64}$'),
    principal text NOT NULL CHECK (principal ~ '^[A-Za-z0-9_.@-]{1,64}$'),
    key_fingerprint text NOT NULL CHECK (key_fingerprint ~ '^SHA256:[A-Za-z0-9+/]{43}$'),
    account_id uuid NOT NULL,
    character_id uuid NOT NULL REFERENCES game_character_roots(character_id),
    world_id uuid NOT NULL CHECK (game_character_is_uuid_v7(world_id)),
    revision bigint NOT NULL CHECK (revision > 0),
    enabled boolean NOT NULL DEFAULT false,
    PRIMARY KEY (environment, principal),
    UNIQUE (environment, key_fingerprint)
);
CREATE INDEX game_adm_g10_staff_enrollment_character ON game_adm_g10_staff_enrollment(character_id);

CREATE TABLE game_adm_g10_pending_gm_grants (
    environment text NOT NULL,
    issuer text NOT NULL CHECK (length(issuer) BETWEEN 1 AND 128),
    operation_id uuid NOT NULL CHECK (game_character_is_uuid_v7(operation_id)),
    principal text NOT NULL,
    account_id uuid NOT NULL,
    character_id uuid NOT NULL REFERENCES game_character_roots(character_id),
    world_id uuid NOT NULL CHECK (game_character_is_uuid_v7(world_id)),
    key_fingerprint text NOT NULL CHECK (key_fingerprint ~ '^SHA256:[A-Za-z0-9+/]{43}$'),
    enrollment_revision bigint NOT NULL CHECK (enrollment_revision > 0),
    expected_roster_revision text NOT NULL CHECK (expected_roster_revision ~ '^[a-f0-9]{64}$'),
    grant_revision bigint NOT NULL CHECK (grant_revision > 0),
    granted_at bigint NOT NULL CHECK (granted_at > 0),
    expires_at bigint NOT NULL CHECK (expires_at > granted_at),
    PRIMARY KEY (environment, issuer, operation_id),
    UNIQUE (environment, principal, grant_revision)
);
CREATE INDEX game_adm_g10_pending_gm_grants_character
    ON game_adm_g10_pending_gm_grants(character_id, environment, expires_at);

-- The restricted effect evidence is append-only. Its source and causation are
-- stable independently of whether an ADM result can be published yet.
CREATE TABLE game_adm_g10_admin_outbox (
    event_id uuid PRIMARY KEY DEFAULT game_character_uuid_v7(),
    environment text NOT NULL,
    issuer text NOT NULL,
    operation_id uuid NOT NULL,
    event_family text NOT NULL DEFAULT 'ADMIN_ACTION' CHECK (event_family = 'ADMIN_ACTION'),
    source text NOT NULL DEFAULT 'ADMIN' CHECK (source = 'ADMIN'),
    reason_ref text NOT NULL CHECK (length(reason_ref) BETWEEN 1 AND 128),
    occurred_at bigint NOT NULL CHECK (occurred_at > 0),
    UNIQUE (environment, issuer, operation_id),
    FOREIGN KEY (environment, issuer, operation_id)
        REFERENCES game_adm_g10_pending_gm_grants(environment, issuer, operation_id)
);

REVOKE ALL ON game_adm_g10_staff_enrollment, game_adm_g10_pending_gm_grants,
    game_adm_g10_admin_outbox FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_adm_g10_staff_enrollment TO oteryn_game_control;
GRANT SELECT ON game_adm_g10_pending_gm_grants, game_adm_g10_admin_outbox TO oteryn_game_control;

CREATE TRIGGER game_adm_g10_pending_gm_grants_immutable BEFORE UPDATE OR DELETE
    ON game_adm_g10_pending_gm_grants FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
CREATE TRIGGER game_adm_g10_admin_outbox_immutable BEFORE UPDATE OR DELETE
    ON game_adm_g10_admin_outbox FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
CREATE TRIGGER game_adm_g10_pending_gm_grants_no_truncate BEFORE TRUNCATE
    ON game_adm_g10_pending_gm_grants EXECUTE FUNCTION game_character_reject_truncate();
CREATE TRIGGER game_adm_g10_admin_outbox_no_truncate BEFORE TRUNCATE
    ON game_adm_g10_admin_outbox EXECUTE FUNCTION game_character_reject_truncate();

CREATE FUNCTION game_adm_g10_gm_grant_has_event() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM game_adm_g10_admin_outbox o
        WHERE (o.environment, o.issuer, o.operation_id, o.occurred_at) =
              (NEW.environment, NEW.issuer, NEW.operation_id, NEW.granted_at)
    ) THEN
        RAISE EXCEPTION 'pending GM grant requires an ADMIN outbox event' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END;
$$;
REVOKE ALL ON FUNCTION game_adm_g10_gm_grant_has_event() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER game_adm_g10_gm_grant_has_event
    AFTER INSERT ON game_adm_g10_pending_gm_grants DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION game_adm_g10_gm_grant_has_event();
