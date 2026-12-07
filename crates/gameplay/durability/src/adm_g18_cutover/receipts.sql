-- Install in the dedicated cutover control database, outside the Game backup scope.
CREATE TABLE public.adm_game_cutover_receipts (
    operation_id uuid PRIMARY KEY,
    intent_digest bytea NOT NULL CHECK (octet_length(intent_digest) = 32),
    restore_event_id uuid UNIQUE NOT NULL,
    recovery_generation numeric(20,0) NOT NULL
        CHECK (recovery_generation BETWEEN 1 AND 18446744073709551615),
    previous_database_oid bigint NOT NULL CHECK (previous_database_oid > 0),
    restored_database_oid bigint NOT NULL CHECK (restored_database_oid > 0),
    CHECK (previous_database_oid <> restored_database_oid)
);
REVOKE ALL ON public.adm_game_cutover_receipts FROM PUBLIC;
