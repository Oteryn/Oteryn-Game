-- A serving Channel has one current bundle binding. The activation issuance
-- keeps its native-entry frame, including on cold boots without a reset row.
CREATE TABLE game_content_activation_bundle_bindings (
    world_id uuid NOT NULL,
    channel_id uuid NOT NULL,
    activation_sequence numeric(20,0) NOT NULL,
    assignment_revision numeric(20,0) NOT NULL,
    map_digest bytea NOT NULL CHECK (octet_length(map_digest)=32),
    frame_digest bytea NOT NULL CHECK (octet_length(frame_digest)=32),
    PRIMARY KEY (world_id,channel_id),
    FOREIGN KEY (world_id,channel_id,activation_sequence)
        REFERENCES game_content_activations(world_id,channel_id,activation_sequence)
);
REVOKE ALL ON game_content_activation_bundle_bindings FROM PUBLIC;
GRANT SELECT, INSERT, UPDATE ON game_content_activation_bundle_bindings TO oteryn_game_runtime;
GRANT SELECT ON game_content_activation_bundle_bindings TO oteryn_game_control;

-- Table grants follow the runtime template. Only the fenced publisher can
-- write rows through RLS, so a runtime SQL session cannot substitute a binding.
ALTER TABLE game_content_activation_bundle_bindings ENABLE ROW LEVEL SECURITY;
CREATE POLICY game_content_activation_bundle_read ON game_content_activation_bundle_bindings
    FOR SELECT TO oteryn_game_runtime, oteryn_game_control USING (true);

CREATE FUNCTION game_content_record_activation_bundle(
    p_world uuid,p_channel uuid,p_sequence numeric,p_server bytea,p_client bytea,
    p_map_revision text,p_frame bytea,
    p_generation numeric,p_assignment numeric,p_node uuid,p_registration numeric,p_secret bytea
) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public,pg_temp AS $$
BEGIN
    IF game_node_prove_current_incarnation(p_node,p_registration,p_secret) IS DISTINCT FROM true THEN
        RAISE EXCEPTION 'bundle publisher is not current' USING ERRCODE='42501';
    END IF;
    PERFORM FROM game_runtime_scope_assignments a
    WHERE a.scope_key=decode('01','hex') || uuid_send(p_world) || uuid_send(p_channel)
      AND a.scope_kind=1 AND a.state=1
      AND a.holder_node_id=p_node AND a.holder_registration_revision=p_registration
      AND a.ownership_generation=p_generation AND a.source_revision=p_assignment
    FOR SHARE;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'bundle publisher does not hold the exact Channel assignment' USING ERRCODE='42501';
    END IF;
    PERFORM pg_advisory_xact_lock(hashtextextended(
        'oteryn:content-activation:' || p_world::text || ':' || p_channel::text,0));
    IF NOT EXISTS (
        SELECT FROM (
            SELECT c.activation_sequence,c.server_artifact_digest,c.client_artifact_digest
            FROM game_content_activations c WHERE c.world_id=p_world AND c.channel_id=p_channel
            ORDER BY c.activation_sequence DESC LIMIT 1
        ) current_activation
        WHERE activation_sequence=p_sequence AND server_artifact_digest=p_server
          AND client_artifact_digest=p_client
    ) THEN
        RAISE EXCEPTION 'bundle publisher activation is stale' USING ERRCODE='23514';
    END IF;
    IF p_map_revision IS NULL OR p_map_revision !~ '^sha256:[0-9a-f]{64}$'
       OR p_frame IS DISTINCT FROM game_elemental_bundle_frame(p_world,p_map_revision) THEN
        RAISE EXCEPTION 'bundle publisher frame does not match its World and map' USING ERRCODE='23514';
    END IF;
    INSERT INTO game_content_activation_bundle_bindings
        (world_id,channel_id,activation_sequence,assignment_revision,map_digest,frame_digest)
    VALUES (p_world,p_channel,p_sequence,p_assignment,sha256(convert_to(p_map_revision,'UTF8')),p_frame)
    ON CONFLICT (world_id,channel_id) DO UPDATE
        SET activation_sequence=EXCLUDED.activation_sequence,assignment_revision=EXCLUDED.assignment_revision,
            map_digest=EXCLUDED.map_digest,frame_digest=EXCLUDED.frame_digest;
END;
$$;
REVOKE ALL ON FUNCTION game_content_record_activation_bundle(
    uuid,uuid,numeric,bytea,bytea,text,bytea,numeric,numeric,uuid,numeric,bytea) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION game_content_record_activation_bundle(
    uuid,uuid,numeric,bytea,bytea,text,bytea,numeric,numeric,uuid,numeric,bytea) TO oteryn_game_runtime;

-- The original scope guard already proves the unique current assignment
-- revision, including its ownership generation and node incarnation.
-- Replace only its Channel frame predicate, preserving the rest of the guard.
DO $migration$
DECLARE
    prior text := 'c.channel_id=NEW.channel_id AND c.frame_binding_digest=NEW.creature_frame_digest';
    extended text := $predicate$c.channel_id=NEW.channel_id AND (
    c.frame_binding_digest=NEW.creature_frame_digest OR EXISTS(
     SELECT FROM game_content_activation_bundle_bindings b
     WHERE b.world_id=c.world_id AND b.channel_id=c.channel_id
      AND b.activation_sequence=c.activation_sequence
      AND b.assignment_revision=(identity->>'assignment_revision')::numeric
      AND b.map_digest=NEW.creature_map_digest AND b.frame_digest=NEW.creature_frame_digest
     FOR SHARE OF b))$predicate$;
    body text := pg_get_functiondef(format('%I.game_spell_registered_global_proven()',current_schema())::regprocedure);
BEGIN
    IF length(body)-length(replace(body,prior,''))<>length(prior) THEN
        RAISE EXCEPTION 'registered Global Channel frame predicate must occur exactly once';
    END IF;
    EXECUTE replace(body,prior,extended);
END
$migration$;
