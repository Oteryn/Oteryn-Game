-- game_admin_disconnect_finish replaces its pending claim with the claim of the
-- terminal receipt. An unjournaled pair, or a disconnect that was pending when the
-- registry was installed, is known only from that first claim. The same operation,
-- delivery and binding may therefore be claimed again; every other pair stays refused.
CREATE FUNCTION admin_identity_claim_evidenced(
    p_provenance jsonb, p_operation uuid, p_delivery uuid, p_binding text
) RETURNS boolean
LANGUAGE sql IMMUTABLE SET search_path = pg_catalog, pg_temp AS $$
    SELECT COALESCE(
        p_provenance @> jsonb_build_object('surface','claim','binding',p_binding)
        OR p_provenance->'import' @> jsonb_build_array(jsonb_build_object(
            'surface','claim','logical_id',p_operation,'delivery_id',p_delivery,
            'legacy_binding',p_binding)), false)
$$;
REVOKE ALL ON FUNCTION admin_identity_claim_evidenced(jsonb,uuid,uuid,text) FROM PUBLIC;

CREATE OR REPLACE FUNCTION admin_identity_claim_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$
DECLARE
    operation public.admin_identity_registry;
    delivery public.admin_identity_registry;
    evidence jsonb := jsonb_build_object('binding',NEW.binding,'surface','claim');
BEGIN
    PERFORM public.admin_identity_lock(NEW.operation_id,NEW.request_id);
    SELECT * INTO operation FROM public.admin_identity_registry WHERE id=NEW.operation_id;
    SELECT * INTO delivery FROM public.admin_identity_registry WHERE id=NEW.request_id;
    IF operation.id IS NULL AND delivery.id IS NULL THEN
        INSERT INTO public.admin_identity_registry(id,role,state,provenance)
            VALUES (NEW.operation_id,'logical','occupied_evidence_only',evidence);
        IF NEW.request_id <> NEW.operation_id THEN
            INSERT INTO public.admin_identity_registry(id,role,logical_id,state,provenance)
                VALUES (NEW.request_id,'delivery',NEW.operation_id,'occupied_evidence_only',evidence);
        END IF;
    ELSIF operation.role = 'logical'
       AND operation.state = 'occupied_evidence_only' AND delivery.state = 'occupied_evidence_only'
       AND public.admin_identity_claim_evidenced(operation.provenance,NEW.operation_id,NEW.request_id,NEW.binding)
       AND public.admin_identity_claim_evidenced(delivery.provenance,NEW.operation_id,NEW.request_id,NEW.binding)
       AND (CASE WHEN NEW.request_id <> NEW.operation_id
                THEN delivery.role = 'delivery' AND delivery.logical_id = NEW.operation_id
                ELSE NOT EXISTS (SELECT FROM public.admin_identity_registry d
                                  WHERE d.logical_id = NEW.operation_id) END)
    THEN
        RETURN NEW;
    ELSIF operation.role IS DISTINCT FROM 'logical' OR operation.state IS DISTINCT FROM 'reserved'
       OR delivery.state IS DISTINCT FROM 'reserved'
       OR (NEW.request_id<>NEW.operation_id AND delivery.logical_id IS DISTINCT FROM NEW.operation_id)
       OR (delivery.provenance ? 'binding' AND delivery.provenance->>'binding' IS DISTINCT FROM NEW.binding)
    THEN
        RAISE EXCEPTION 'claim does not match the reserved pair' USING ERRCODE='23505';
    END IF;
    RETURN NEW;
END;
$$;
REVOKE ALL ON FUNCTION admin_identity_claim_guard() FROM PUBLIC;
