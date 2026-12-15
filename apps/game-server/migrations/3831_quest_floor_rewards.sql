-- Source-authored native USE output, committed with its Quest receipt and Ground root.
CREATE TABLE game_quest_floor_rewards (
    transaction_id UUID PRIMARY KEY CHECK(game_character_is_uuid_v7(transaction_id)),
    event_id UUID NOT NULL UNIQUE CHECK(game_character_is_uuid_v7(event_id)),
    item_instance_id UUID NOT NULL UNIQUE CHECK(game_character_is_uuid_v7(item_instance_id)),
    character_id UUID NOT NULL REFERENCES game_character_roots,
    game_session_id UUID NOT NULL,
    command_id NUMERIC(20,0) NOT NULL CHECK(command_id BETWEEN 1 AND 18446744073709551615),
    transition_key TEXT NOT NULL CHECK(octet_length(transition_key) BETWEEN 1 AND 256),
    world_id UUID NOT NULL,
    channel_id UUID NOT NULL,
    scope_generation NUMERIC(20,0) NOT NULL CHECK(scope_generation BETWEEN 1 AND 18446744073709551615),
    position BYTEA NOT NULL CHECK(octet_length(position)=10),
    map_revision TEXT NOT NULL CHECK(octet_length(map_revision) BETWEEN 1 AND 512),
    content_revision TEXT NOT NULL CHECK(content_revision ~ '^sha256:[0-9a-f]{64}$'),
    frame BYTEA NOT NULL CHECK(octet_length(frame)=32),
    item_key TEXT NOT NULL CHECK(item_key ~ '^oteryn:item\.tibia\.i[1-9][0-9]{0,4}$'),
    item_revision TEXT NOT NULL CHECK(octet_length(item_revision) BETWEEN 1 AND 512),
    occurred_at BIGINT NOT NULL CHECK(occurred_at>0),
    envelope_sha256 BYTEA NOT NULL CHECK(octet_length(envelope_sha256)=32),
    created_xact_id XID8 NOT NULL DEFAULT pg_current_xact_id(),
    UNIQUE(character_id,game_session_id,command_id,transition_key)
);

CREATE FUNCTION game_quest_floor_reward_complete(p_item UUID) RETURNS void LANGUAGE plpgsql AS $$
DECLARE r game_quest_floor_rewards%ROWTYPE;
BEGIN
    SELECT * INTO r FROM game_quest_floor_rewards WHERE item_instance_id=p_item;
    IF r.transaction_id IS NULL OR r.created_xact_id<>pg_current_xact_id()
        OR NOT EXISTS(
            SELECT 1 FROM game_character_quest_receipts q JOIN game_character_roots c USING(character_id)
            WHERE q.character_id=r.character_id AND c.world_id=r.world_id AND q.cause_kind='use'
              AND q.cause_id=r.game_session_id AND q.cause_ordinal=r.command_id AND q.transition_key=r.transition_key
              AND q.created_xact_id=pg_current_xact_id() AND q.values_before<>q.values_after)
        OR NOT EXISTS(
            SELECT 1 FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id,world_id)
            WHERE i.item_instance_id=p_item AND i.world_id=r.world_id AND i.minted_transaction_id=r.transaction_id
              AND i.definition_family='Item' AND i.definition_production_key=r.item_key
              AND i.definition_revision_ref=r.item_revision AND i.lifecycle=1 AND i.quantity=1
              AND g.scope_kind=1 AND g.channel_id=r.channel_id AND g.runtime_scope_ownership_generation=r.scope_generation
              AND g.spatial_position=r.position AND g.map_revision=r.map_revision AND g.content_revision=r.content_revision
              AND g.native_room_placement_context=r.frame AND g.corpse_ref=convert_to('quest-floor-reward-v1','UTF8'))
        OR NOT EXISTS(
            SELECT 1 FROM game_item_audit_outbox o WHERE o.event_id=r.event_id AND o.transaction_id=r.transaction_id
              AND o.item_instance_id=p_item AND o.event_type_id=2 AND o.occurred_at=r.occurred_at
              AND o.envelope_sha256=r.envelope_sha256 AND sha256(o.envelope)=r.envelope_sha256)
    THEN
        RAISE EXCEPTION 'incomplete Quest floor reward';
    END IF;
END $$;

CREATE FUNCTION game_quest_floor_reward_consistent() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM game_quest_floor_reward_complete(NEW.item_instance_id);
    RETURN NULL;
END $$;

CREATE FUNCTION game_item_quest_floor_reward_source(p_item UUID) RETURNS boolean
LANGUAGE sql STABLE SECURITY DEFINER AS $$
    SELECT EXISTS(SELECT 1 FROM game_quest_floor_rewards WHERE item_instance_id=p_item)
$$;

CREATE CONSTRAINT TRIGGER game_quest_floor_reward_consistent AFTER INSERT ON game_quest_floor_rewards
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_quest_floor_reward_consistent();
CREATE TRIGGER game_quest_floor_reward_immutable BEFORE UPDATE OR DELETE ON game_quest_floor_rewards
    FOR EACH ROW EXECUTE FUNCTION game_item_immutable();
CREATE TRIGGER game_quest_floor_reward_no_truncate BEFORE TRUNCATE ON game_quest_floor_rewards
    FOR EACH STATEMENT EXECUTE FUNCTION game_item_immutable();

DO $migration$
DECLARE n TEXT; body TEXT; begin_at INT; original TEXT;
BEGIN
    FOREACH n IN ARRAY ARRAY['game_item_mint_consistency_guard','game_item_ground_insertion_guard'] LOOP
        body:=pg_get_functiondef((n||'()')::regprocedure);
        begin_at:=regexp_instr(body,E'\\mBEGIN\\M',1,1,0,'i');
        IF begin_at=0 THEN RAISE EXCEPTION 'unexpected Ground proof body: %',n; END IF;
        EXECUTE overlay(body placing $arm$BEGIN
            IF EXISTS(SELECT 1 FROM game_quest_floor_rewards
                WHERE item_instance_id=NEW.item_instance_id AND created_xact_id=pg_current_xact_id()) THEN
                PERFORM game_quest_floor_reward_complete(NEW.item_instance_id);
                RETURN NULL;
            END IF;
$arm$ from begin_at for 5);
    END LOOP;
    body:=pg_get_functiondef('game_item_loop_line_admit()'::regprocedure);
    original:='game_item_map_harvest_source(NEW.item_instance_id)';
    IF position(original IN body)=0 THEN RAISE EXCEPTION 'missing Ground pickup owner'; END IF;
    EXECUTE replace(body,original,'('||original||' OR game_item_quest_floor_reward_source(NEW.item_instance_id))');
    EXECUTE format('ALTER FUNCTION game_quest_floor_reward_complete(uuid) SET search_path=pg_catalog,%I,pg_temp',current_schema());
    EXECUTE format('ALTER FUNCTION game_quest_floor_reward_consistent() SET search_path=pg_catalog,%I,pg_temp',current_schema());
    EXECUTE format('ALTER FUNCTION game_item_quest_floor_reward_source(uuid) SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $migration$;

REVOKE ALL ON game_quest_floor_rewards FROM PUBLIC;
REVOKE ALL ON FUNCTION game_quest_floor_reward_complete(UUID),game_quest_floor_reward_consistent(),
    game_item_quest_floor_reward_source(UUID) FROM PUBLIC;
GRANT SELECT,INSERT ON game_quest_floor_rewards TO oteryn_game_runtime;
GRANT SELECT ON game_quest_floor_rewards TO oteryn_game_control;
GRANT EXECUTE ON FUNCTION game_quest_floor_reward_complete(UUID),game_quest_floor_reward_consistent(),
    game_item_quest_floor_reward_source(UUID) TO oteryn_game_runtime;
