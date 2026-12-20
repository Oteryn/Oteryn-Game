-- Preserve the original result candidate when the delivery queue retires.
-- This is control-plane evidence. Recovery still has to verify the result.
LOCK TABLE public.admin_result_delivery IN SHARE ROW EXCLUSIVE MODE;

CREATE TABLE public.admin_identity_journal_evidence (
    id uuid PRIMARY KEY REFERENCES public.admin_identity_registry(id),
    body jsonb NOT NULL
);
REVOKE ALL ON public.admin_identity_journal_evidence FROM PUBLIC;
GRANT SELECT ON public.admin_identity_journal_evidence TO oteryn_game_control;

CREATE FUNCTION public.admin_identity_retain_journal_result(p_delivery public.admin_result_delivery)
RETURNS void LANGUAGE sql SET search_path = pg_catalog, pg_temp AS $$
    INSERT INTO public.admin_identity_journal_evidence (id, body)
    SELECT i.id, p_delivery.body
    FROM public.admin_identity_registry i
    WHERE i.id = p_delivery.request_id
      AND i.state = 'reserved' AND i.source = 'platform'
      AND i.role IN ('logical', 'delivery')
      AND (i.claimant, i.claimant_epoch) = (p_delivery.agent_id, p_delivery.owner_epoch)
      AND i.provenance->'request' = p_delivery.request
      AND i.provenance->>'binding' = p_delivery.binding
      AND p_delivery.body->>'request_id' = i.id::text
      AND p_delivery.body->>'admin_operation_id' = COALESCE(i.logical_id, i.id)::text
      AND p_delivery.body->>'agent_id' = i.claimant
      AND p_delivery.body->>'status' IN ('succeeded', 'failed', 'rejected', 'expired', 'cancelled')
      AND p_delivery.body->>'signature' ~ '^[A-Za-z0-9_-]{86}$'
    ON CONFLICT (id) DO NOTHING
$$;
REVOKE ALL ON FUNCTION public.admin_identity_retain_journal_result(public.admin_result_delivery)
    FROM PUBLIC;

CREATE FUNCTION public.admin_identity_journal_retain() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
BEGIN
    PERFORM public.admin_identity_retain_journal_result(NEW);
    RETURN NEW;
END;
$$;
REVOKE ALL ON FUNCTION public.admin_identity_journal_retain() FROM PUBLIC;

-- On insert, the existing journal guard binds the registry before retention.
-- Staging can also replace a legacy body whose IDs do not match its queue row.
CREATE TRIGGER admin_identity_journal_retain AFTER INSERT OR UPDATE OF body ON public.admin_result_delivery
    FOR EACH ROW WHEN (NEW.body IS NOT NULL)
    EXECUTE FUNCTION public.admin_identity_journal_retain();

DO $$
BEGIN
    PERFORM public.admin_identity_retain_journal_result(d)
    FROM public.admin_result_delivery d WHERE d.body IS NOT NULL;
END;
$$;
