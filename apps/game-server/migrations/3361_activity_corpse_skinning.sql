-- Retain the tagged Ground address that admitted the action. Existing receipts
-- continue to name their Channel. A private activity never borrows that identity.
ALTER TABLE game_corpse_skinning_records
    ALTER COLUMN channel_id DROP NOT NULL,
    ADD COLUMN instance_id UUID CHECK (game_character_is_uuid_v7(instance_id)),
    ADD CONSTRAINT game_corpse_skinning_scope CHECK (num_nonnulls(channel_id,instance_id)=1);

CREATE OR REPLACE FUNCTION game_skinning_prior_ground(p_item UUID,p_generation NUMERIC) RETURNS BOOLEAN
LANGUAGE sql STABLE STRICT AS $$
    SELECT EXISTS (
        SELECT 1 FROM game_item_ground_locations g
        JOIN game_item_instances i USING(item_instance_id,world_id)
        JOIN game_corpse_source_races race ON race.item_instance_id=i.item_instance_id
          AND race.mint_transaction_id=i.minted_transaction_id
        JOIN game_item_mint_receipts m ON m.item_instance_id=i.item_instance_id AND m.transaction_id=i.minted_transaction_id
        JOIN game_runtime_scope_assignments a ON a.scope_key=game_item_death_scope_key(g.world_id,g.scope_kind,g.channel_id,g.instance_id)
        WHERE i.item_instance_id=p_item
          AND a.state=1 AND a.ownership_generation=p_generation AND g.runtime_scope_ownership_generation<p_generation
          AND m.death_world_id=g.world_id AND m.materialized_at IS NOT NULL
          AND m.loot_purpose_key='CORPSE_MATERIALIZATION' AND m.draw_ordinal=0
          AND (game_ordinary_corpse_loop_ground(p_item) OR (
              m.death_scope_key=a.scope_key AND m.death_scope_ownership_generation=g.runtime_scope_ownership_generation
              AND g.corpse_ref=(CASE
                    WHEN m.death_scope_kind=1 THEN uuid_send(m.death_world_id)||uuid_send(m.death_channel_id)
                    -- Retained native Instance refs used a literal tag after the world UUID.
                    WHEN octet_length(g.corpse_ref)=61 THEN uuid_send(m.death_world_id)||'instance:'::bytea||uuid_send(m.death_instance_id)
                    ELSE decode('02','hex')||uuid_send(m.death_world_id)||uuid_send(m.death_instance_id)
                  END)
                ||game_activity_native_step_u64(m.death_scope_ownership_generation)
                ||substring(int8send(m.death_actor_local_id) from 5 for 4)
                ||game_activity_native_step_u64(m.death_actor_local_generation))))
$$;

DO $migration$
DECLARE
    guard REGPROCEDURE;
    body TEXT;
    anchor CONSTANT TEXT := 'g.channel_id=NEW.channel_id';
BEGIN
    EXECUTE format('ALTER FUNCTION game_skinning_prior_ground(UUID,NUMERIC) SET search_path=pg_catalog,%I,pg_temp',current_schema());
    FOREACH guard IN ARRAY ARRAY['game_corpse_skinning_admit()'::regprocedure,
                                 'game_corpse_skinning_complete()'::regprocedure] LOOP
        body := pg_get_functiondef(guard);
        IF (length(body)-length(replace(body,anchor,'')))/length(anchor) <> 1 THEN
            RAISE EXCEPTION 'Unexpected Ground scope proof in %',guard;
        END IF;
        body := replace(body,anchor,
            '(g.channel_id,g.instance_id) IS NOT DISTINCT FROM (NEW.channel_id,NEW.instance_id)');
        IF guard='game_corpse_skinning_complete()'::regprocedure THEN
            -- The deferred craft row supplies the session and character. Bind the
            -- new Instance address to that activity's committed participant.
            body := replace(body,'AND c.world_id=i.world_id',$session$
                AND (NEW.instance_id IS NULL OR EXISTS (
                    SELECT 1 FROM game_durability_reconnect_sessions session
                    WHERE session.game_session_id=c.game_session_id AND session.character_id=c.character_id
                      AND session.runtime_scope_world_id=c.world_id AND session.runtime_scope_kind=2
                      AND session.runtime_scope_instance_id=NEW.instance_id
                      AND session.scope_ownership_generation=NEW.scope_ownership_generation
                      AND game_activity_session_origin_valid(c.game_session_id,c.character_id)))
                AND c.world_id=i.world_id$session$);
        END IF;
        EXECUTE body;
    END LOOP;
END $migration$;
