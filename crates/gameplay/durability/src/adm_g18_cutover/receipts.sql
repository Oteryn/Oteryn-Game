-- Install in the dedicated cutover control database, outside the Game backup scope.
CREATE TABLE public.adm_game_cutover_receipts (
    operation_id uuid PRIMARY KEY,
    intent_digest bytea NOT NULL CHECK (octet_length(intent_digest) = 32),
    restore_event_id uuid UNIQUE NOT NULL,
    recovery_generation numeric(20,0) NOT NULL
        CHECK (recovery_generation BETWEEN 1 AND 18446744073709551615),
    restore_notice text NOT NULL CHECK (octet_length(restore_notice) BETWEEN 1 AND 512),
    effect_deadline timestamptz NOT NULL,
    previous_database_oid bigint NOT NULL CHECK (previous_database_oid > 0),
    restored_database_oid bigint NOT NULL CHECK (restored_database_oid > 0),
    CHECK (previous_database_oid <> restored_database_oid)
);
REVOKE ALL ON public.adm_game_cutover_receipts FROM PUBLIC;

CREATE FUNCTION public.adm_game_cutover_deadline() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog AS $$
BEGIN
    IF clock_timestamp() >= NEW.effect_deadline THEN
        RAISE EXCEPTION 'ADM-G18 cutover deadline elapsed' USING ERRCODE = 'AD001';
    END IF;
    RETURN NULL;
END
$$;
CREATE CONSTRAINT TRIGGER adm_game_cutover_deadline
    AFTER INSERT ON public.adm_game_cutover_receipts
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION public.adm_game_cutover_deadline();
REVOKE ALL ON FUNCTION public.adm_game_cutover_deadline() FROM PUBLIC;
