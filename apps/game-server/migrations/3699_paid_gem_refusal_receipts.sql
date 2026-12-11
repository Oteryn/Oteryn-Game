-- Paid Atelier and Replace Vessel refusals use their writers' occurrence locks.
-- Their receipts bind the original intent without a Character or asset successor.
-- A non-wire caller has no reply to encode. Every emitted board is stored at the decision.
CREATE TABLE IF NOT EXISTS game_character_atelier_refusal_receipts (
    character_id UUID NOT NULL REFERENCES game_character_roots(character_id),
    operation_id UUID NOT NULL CHECK (game_character_is_uuid_v7(operation_id)),
    request_binding BYTEA NOT NULL CHECK (octet_length(request_binding) = 32),
    refusal BYTEA NOT NULL CHECK (refusal = '\x01'::bytea),
    legacy_reply BYTEA CHECK (octet_length(legacy_reply) BETWEEN 1 AND 16384),
    board_reply BYTEA CHECK (octet_length(board_reply) BETWEEN 1 AND 16384),
    CHECK ((legacy_reply IS NULL) = (board_reply IS NULL)),
    PRIMARY KEY (character_id, operation_id)
);

CREATE TABLE IF NOT EXISTS game_character_vessel_refusal_receipts (
    character_id UUID NOT NULL REFERENCES game_character_roots(character_id),
    operation_id UUID NOT NULL CHECK (game_character_is_uuid_v7(operation_id)),
    request_binding BYTEA NOT NULL CHECK (octet_length(request_binding) = 33),
    refusal BYTEA NOT NULL CHECK (
        octet_length(refusal) = 1 AND refusal BETWEEN '\x00'::bytea AND '\x0b'::bytea
    ),
    board_reply BYTEA CHECK (octet_length(board_reply) BETWEEN 1 AND 16384),
    PRIMARY KEY (character_id, operation_id)
);

REVOKE ALL ON game_character_atelier_refusal_receipts, game_character_vessel_refusal_receipts FROM PUBLIC;
GRANT SELECT, INSERT ON game_character_atelier_refusal_receipts, game_character_vessel_refusal_receipts TO oteryn_game_runtime;
GRANT SELECT ON game_character_atelier_refusal_receipts, game_character_vessel_refusal_receipts TO oteryn_game_control;

DROP TRIGGER IF EXISTS game_character_atelier_refusal_immutable ON game_character_atelier_refusal_receipts;
CREATE TRIGGER game_character_atelier_refusal_immutable
    BEFORE UPDATE OR DELETE ON game_character_atelier_refusal_receipts
    FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
DROP TRIGGER IF EXISTS game_character_atelier_refusal_no_truncate ON game_character_atelier_refusal_receipts;
CREATE TRIGGER game_character_atelier_refusal_no_truncate
    BEFORE TRUNCATE ON game_character_atelier_refusal_receipts
    EXECUTE FUNCTION game_character_reject_truncate();

DROP TRIGGER IF EXISTS game_character_vessel_refusal_immutable ON game_character_vessel_refusal_receipts;
CREATE TRIGGER game_character_vessel_refusal_immutable
    BEFORE UPDATE OR DELETE ON game_character_vessel_refusal_receipts
    FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
DROP TRIGGER IF EXISTS game_character_vessel_refusal_no_truncate ON game_character_vessel_refusal_receipts;
CREATE TRIGGER game_character_vessel_refusal_no_truncate
    BEFORE TRUNCATE ON game_character_vessel_refusal_receipts
    EXECUTE FUNCTION game_character_reject_truncate();
