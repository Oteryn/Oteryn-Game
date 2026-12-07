-- A host start checks the exact installed one-launch binding and Channel.
-- A ready guard is committed only after the current incarnation attests in
-- game_runtime_attest_readiness; the attestation row itself is transient.
CREATE FUNCTION admin_read.host_start_readiness(
    p_launch_binding text, p_world_id uuid, p_channel_id uuid
) RETURNS TABLE (
    authorization_available boolean, node_id uuid, registration_revision text, ownership_generation text,
    publication_revision text
)
LANGUAGE sql STABLE SECURITY DEFINER
SET search_path = pg_catalog, pg_temp
AS $$
    SELECT a.consumed_node_id IS NULL AND NOT EXISTS (
               SELECT 1 FROM public.game_node_bootstrap_authorization_revocations AS r
                WHERE r.authorization_digest = a.authorization_digest
           ), n.node_id, n.registration_revision::text,
           s.ownership_generation::text, g.publication_revision::text
      FROM public.game_node_bootstrap_authorizations AS a
      LEFT JOIN public.game_node_registrations AS n
        ON n.node_id = a.consumed_node_id AND n.authorization_digest = a.authorization_digest
       AND n.launch_binding = a.launch_binding
      LEFT JOIN public.game_runtime_scope_assignments AS s
        ON s.scope_key = '\x01'::bytea || uuid_send(p_world_id) || uuid_send(p_channel_id)
       AND s.world_id = p_world_id AND s.channel_id = p_channel_id
       AND s.state = 1 AND n.state = 1
       AND s.holder_node_id = n.node_id
       AND s.holder_registration_revision = n.registration_revision
      LEFT JOIN public.game_durability_admission_runtime_guards AS g
        ON g.scope_key = s.scope_key
       AND g.ownership_generation = s.ownership_generation AND g.ready
     WHERE a.launch_binding = p_launch_binding
$$;

REVOKE ALL ON FUNCTION admin_read.host_start_readiness(text, uuid, uuid) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION admin_read.host_start_readiness(text, uuid, uuid) TO oteryn_game_admin_read;
