-- GPO-8 receipts. The same transaction writes the native appearance receipt
-- (including the complete before selection) and the owner-only projection.
CREATE TABLE game_admin_outfit_corrections (
    issuer_id TEXT NOT NULL CHECK (octet_length(issuer_id) BETWEEN 1 AND 128),
    operation_id UUID NOT NULL,
    intent_digest BYTEA NOT NULL CHECK (octet_length(intent_digest) = 32),
    snapshot_ref UUID NOT NULL UNIQUE
        REFERENCES game_character_appearance_receipts(appearance_occurrence_id),
    admin_id TEXT NOT NULL CHECK (octet_length(admin_id) BETWEEN 1 AND 128),
    account_id UUID NOT NULL,
    world_id UUID NOT NULL,
    reason_code TEXT NOT NULL,
    case_ref TEXT NOT NULL,
    evidence_ref TEXT NOT NULL,
    checked_entitlement_revision TEXT NOT NULL,
    projection_revision BIGINT NOT NULL CHECK (projection_revision > 0),
    completed_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (issuer_id, operation_id)
);
REVOKE ALL ON game_admin_outfit_corrections FROM PUBLIC;
GRANT SELECT, INSERT ON game_admin_outfit_corrections TO oteryn_game_runtime;
GRANT SELECT ON game_admin_outfit_corrections TO oteryn_game_control;
