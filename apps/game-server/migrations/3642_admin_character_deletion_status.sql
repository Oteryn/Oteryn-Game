-- GPO-6: Character Authority exposes one private, bounded status lookup.
CREATE FUNCTION admin_read.character_deletion_status(
    subject_world uuid, subject_account uuid, subject_character uuid, schedule uuid
) RETURNS jsonb
LANGUAGE sql STABLE SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
    SELECT CASE
        WHEN r.character_id IS NULL THEN to_jsonb('SCOPE_DENIED'::text)
        WHEN s.operation_id IS NULL THEN to_jsonb('DELETION_STATUS_UNAVAILABLE'::text)
        WHEN d.operation_id IS DISTINCT FROM schedule THEN
            CASE WHEN EXISTS (
                SELECT 1 FROM public.game_character_service_changes c
                JOIN public.game_character_service_receipts cr ON cr.operation_id = c.operation_id
                WHERE c.character_id = r.character_id AND c.new_revision = s.new_revision + 1
                  AND c.purpose = 'CANCEL'
                  AND convert_from(cr.intent, 'UTF8')::jsonb->>'deletion_operation_id' = schedule::text
            ) THEN to_jsonb('DELETION_SCHEDULE_SUPERSEDED'::text)
              ELSE to_jsonb('DELETION_STATUS_UNAVAILABLE'::text)
            END
        WHEN o.character_id IS NULL
          OR o.quarantined
          OR o.projection_epoch IS DISTINCT FROM f.projection_epoch
          OR o.snapshot->>'world_id' IS DISTINCT FROM subject_world::text
          OR f.quarantined_epoch >= f.projection_epoch
          OR o.snapshot->>'character_revision' IS DISTINCT FROM r.character_revision::text
          OR o.snapshot->>'deletion_operation_id' IS DISTINCT FROM schedule::text
          OR o.snapshot->>'deletion_effective_at' IS DISTINCT FROM d.effective_at::text
          OR o.snapshot->>'lifecycle' IS DISTINCT FROM
             CASE r.lifecycle WHEN 3 THEN 'DELETION_PENDING' WHEN 4 THEN 'DELETED' END
            THEN to_jsonb('DELETION_STATUS_UNAVAILABLE'::text)
        WHEN r.lifecycle = 3 AND d.finalized_at IS NULL THEN
            jsonb_build_object(
                'lifecycle', 'DELETION_PENDING',
                'deletion_effective_at', d.effective_at::text,
                'character_revision', r.character_revision::text,
                'projection_epoch', o.projection_epoch::text,
                'projection_revision', o.projection_revision::text,
                'source_observed_at', o.observed_at::text
            )
        WHEN r.lifecycle = 4 AND fin.character_id IS NOT NULL THEN
            jsonb_build_object(
                'lifecycle', 'DELETED',
                'deletion_effective_at', d.effective_at::text,
                'character_revision', r.character_revision::text,
                'projection_epoch', o.projection_epoch::text,
                'projection_revision', o.projection_revision::text,
                'source_observed_at', o.observed_at::text,
                'tombstone_ref', d.operation_id::text,
                'finalized_at', d.finalized_at::text
            )
        ELSE to_jsonb('DELETION_STATUS_UNAVAILABLE'::text)
    END
    FROM (SELECT true AS singleton) AS anchor
    LEFT JOIN public.game_character_roots r
        ON r.character_id = subject_character AND r.account_id = subject_account
        AND r.world_id = subject_world
    LEFT JOIN public.game_character_service_changes s
        ON s.character_id = r.character_id AND s.operation_id = schedule AND s.purpose = 'SCHEDULE'
        AND EXISTS (
            SELECT 1 FROM public.game_character_service_receipts sr
            WHERE sr.operation_id = schedule
              AND convert_from(sr.intent, 'UTF8')::jsonb->>'account_id' = subject_account::text
        )
    LEFT JOIN public.game_character_service_deletions d
        ON d.character_id = r.character_id AND d.account_id = subject_account
    LEFT JOIN public.game_character_service_changes fin
        ON fin.character_id = r.character_id AND fin.new_revision = r.character_revision
        AND fin.purpose = 'FINALIZE' AND fin.occurred_at = d.finalized_at
    LEFT JOIN public.game_character_service_outbox o
        ON o.character_id = r.character_id AND o.account_id = subject_account
    LEFT JOIN public.game_character_service_feed f ON f.singleton = anchor.singleton
$$;
REVOKE ALL ON FUNCTION admin_read.character_deletion_status(uuid,uuid,uuid,uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION admin_read.character_deletion_status(uuid,uuid,uuid,uuid)
    TO oteryn_game_admin_read;

-- The existing ADM store inserts the receipt and audit in one transaction. Keep
-- the subject and the observed evidence stable through that transaction's commit.
CREATE FUNCTION admin_read.guard_character_deletion_status_receipt()
RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
DECLARE
    request_body jsonb := convert_from(NEW.canonical_request, 'UTF8')::jsonb;
    subject_world uuid := (NEW.target->>'world_id')::uuid;
    subject_account uuid := (NEW.target->>'account_ref')::uuid;
    subject_character uuid := (NEW.target->>'character_id')::uuid;
    schedule uuid := (request_body->'params'->>'schedule_operation_id')::uuid;
    retained_result jsonb;
BEGIN
    PERFORM 1 FROM public.game_character_roots
        WHERE character_id = subject_character AND account_id = subject_account AND world_id = subject_world
        FOR SHARE;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'character deletion read scope changed' USING ERRCODE = '42501';
    END IF;

    SELECT result->'result' INTO retained_result FROM public.admin_idempotency
      WHERE admin_operation_id = NEW.admin_operation_id;
    IF request_body->'actor'->>'permission' IS DISTINCT FROM 'game.player.deletion.status.read'
       OR request_body->'target' IS DISTINCT FROM NEW.target
       OR jsonb_typeof(retained_result) IS DISTINCT FROM 'object'
       OR retained_result IS DISTINCT FROM
          admin_read.character_deletion_status(subject_world, subject_account, subject_character, schedule)
    THEN
        RAISE EXCEPTION 'character deletion read evidence changed' USING ERRCODE = '42501';
    END IF;
    RETURN NEW;
END
$$;
REVOKE ALL ON FUNCTION admin_read.guard_character_deletion_status_receipt() FROM PUBLIC;
CREATE TRIGGER admin_character_deletion_status_receipt_scope
    BEFORE INSERT ON public.admin_command_ledger FOR EACH ROW
    WHEN (NEW.operation = 'character.deletion.status.get' AND NEW.status = 'succeeded')
    EXECUTE FUNCTION admin_read.guard_character_deletion_status_receipt();
