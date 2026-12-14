-- Enable provisioned Game authority snapshots after the revision-zero foundation.
-- The earlier activation migration may already have installed the same checks.
ALTER TABLE public.admin_effect_authority
    DROP CONSTRAINT admin_effect_authority_revision_check,
    DROP CONSTRAINT admin_effect_authority_environment_check,
    DROP CONSTRAINT admin_effect_authority_grants_check,
    DROP CONSTRAINT IF EXISTS admin_effect_authority_check,
    ADD CHECK (revision >= 0),
    ADD CHECK (environment IN ('test', 'pre-production', 'staging')),
    ADD CHECK (jsonb_typeof(grants) = 'array'),
    ADD CONSTRAINT admin_effect_authority_activation_check
        CHECK ((revision = 0) = (environment IS NULL));

CREATE OR REPLACE FUNCTION game_admin_replace_effect_authority(
    p_environment text, p_revision bigint, p_grants jsonb
) RETURNS boolean
LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    IF p_environment IS NULL OR p_revision IS NULL OR p_revision <= 0
        OR jsonb_typeof(p_grants) IS DISTINCT FROM 'array'
        OR jsonb_array_length(p_grants) > 4096 OR octet_length(p_grants::text) > 2097152 THEN
        RETURN false;
    END IF;
    UPDATE public.admin_effect_authority
    SET environment = p_environment, revision = p_revision, grants = p_grants
    WHERE singleton AND revision < p_revision
      AND (environment IS NULL OR environment = p_environment);
    RETURN FOUND;
END;
$$;

REVOKE ALL ON FUNCTION game_admin_replace_effect_authority(text, bigint, jsonb) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_admin_replace_effect_authority(text, bigint, jsonb) TO oteryn_game_control;

CREATE OR REPLACE FUNCTION game_admin_set_effect_owner(p_route text, p_agent text, p_epoch bigint)
RETURNS boolean LANGUAGE plpgsql SECURITY DEFINER SET search_path = pg_catalog, public, pg_temp AS $$
BEGIN
    INSERT INTO public.admin_effect_owners AS owner(route, agent_id, owner_epoch)
    VALUES (p_route, p_agent, p_epoch)
    ON CONFLICT (route) DO UPDATE SET agent_id = excluded.agent_id, owner_epoch = excluded.owner_epoch
    WHERE owner.owner_epoch < excluded.owner_epoch;
    RETURN FOUND;
END;
$$;
