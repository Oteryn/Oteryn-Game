-- Paid Atelier and Replace Vessel refusals use their writers' occurrence locks.
-- Their receipts bind the original intent without a Character or asset successor.
CREATE TABLE game_character_atelier_refusal_receipts (
    character_id UUID NOT NULL REFERENCES game_character_roots(character_id),
    operation_id UUID NOT NULL CHECK (game_character_is_uuid_v7(operation_id)),
    request_binding BYTEA NOT NULL CHECK (octet_length(request_binding) = 32),
    refusal BYTEA NOT NULL CHECK (refusal = '\x01'::bytea),
    PRIMARY KEY (character_id, operation_id)
);

CREATE TABLE game_character_vessel_refusal_receipts (
    character_id UUID NOT NULL REFERENCES game_character_roots(character_id),
    operation_id UUID NOT NULL CHECK (game_character_is_uuid_v7(operation_id)),
    request_binding BYTEA NOT NULL CHECK (octet_length(request_binding) = 33),
    refusal BYTEA NOT NULL CHECK (
        octet_length(refusal) = 1 AND refusal BETWEEN '\x00'::bytea AND '\x0b'::bytea
    ),
    PRIMARY KEY (character_id, operation_id)
);

REVOKE ALL ON game_character_atelier_refusal_receipts, game_character_vessel_refusal_receipts FROM PUBLIC;
GRANT SELECT, INSERT ON game_character_atelier_refusal_receipts, game_character_vessel_refusal_receipts TO oteryn_game_runtime;
GRANT SELECT ON game_character_atelier_refusal_receipts, game_character_vessel_refusal_receipts TO oteryn_game_control;

CREATE TRIGGER game_character_atelier_refusal_immutable
    BEFORE UPDATE OR DELETE ON game_character_atelier_refusal_receipts
    FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
CREATE TRIGGER game_character_atelier_refusal_no_truncate
    BEFORE TRUNCATE ON game_character_atelier_refusal_receipts
    EXECUTE FUNCTION game_character_reject_truncate();

CREATE TRIGGER game_character_vessel_refusal_immutable
    BEFORE UPDATE OR DELETE ON game_character_vessel_refusal_receipts
    FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
CREATE TRIGGER game_character_vessel_refusal_no_truncate
    BEFORE TRUNCATE ON game_character_vessel_refusal_receipts
    EXECUTE FUNCTION game_character_reject_truncate();
