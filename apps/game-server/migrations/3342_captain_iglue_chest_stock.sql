-- The daily contents of the one native left chest belong to its Channel.
-- Character quest receipts still record who collected the letter and the fish.
CREATE TABLE game_captain_iglue_chest_stock (
    world_id UUID NOT NULL CHECK (game_node_is_uuid_v7(world_id)),
    channel_id UUID NOT NULL CHECK (game_node_is_uuid_v7(channel_id)),
    collected_at BIGINT NOT NULL CHECK (collected_at >= 0),
    PRIMARY KEY (world_id, channel_id)
);
REVOKE ALL ON game_captain_iglue_chest_stock FROM PUBLIC;
GRANT SELECT ON game_captain_iglue_chest_stock TO oteryn_game_runtime;
GRANT SELECT ON game_captain_iglue_chest_stock TO oteryn_game_control;

-- Only a new collection receipt can advance stock. The mint reservation and
-- live session supply the Channel, so the collector cannot choose a stock row.
CREATE FUNCTION game_captain_iglue_collect_stock() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE
    stock_world UUID;
    stock_channel UUID;
BEGIN
    IF NEW.cause_kind <> 'use'
       OR NEW.quest_key <> 'oteryn:quest.captain_iglues_treasure_quest'
       OR NEW.track_keys IS DISTINCT FROM ARRAY['oteryn:quest-progress/qready1-clock/captain-iglues-left-chest']
    THEN
        RAISE EXCEPTION 'invalid Captain Iglue collection receipt' USING ERRCODE='23514';
    END IF;

    SELECT v.world_id, v.channel_id INTO STRICT stock_world, stock_channel
    FROM game_reward_claim_mint_receipts m
    JOIN game_reward_claim_mint_reservations v USING (transaction_id, game_session_id, command_id, character_id)
    JOIN game_durability_reconnect_sessions s ON s.game_session_id=m.game_session_id
      AND s.character_id=m.character_id AND s.world_id=v.world_id
    JOIN game_durability_admission_character_guards c ON c.character_id=s.character_id
    JOIN game_runtime_scope_assignments a
      ON a.scope_key = decode('01','hex') || uuid_send(v.world_id) || uuid_send(v.channel_id)
    WHERE m.game_session_id=NEW.cause_id AND m.command_id=NEW.cause_ordinal AND m.character_id=NEW.character_id
      AND m.created_xact_id=pg_current_xact_id()
      AND m.claim_production_key='oteryn:quest-source-use/' || encode(sha256(
          convert_to('oteryn:quest-source-use:v1','UTF8') || decode('00','hex') || uuid_send(m.character_id)
          || uuid_send(m.game_session_id) || convert_to(m.command_id::text || ':' || NEW.transition_key,'UTF8')), 'hex')
      AND s.session_state IN (1,2) AND s.runtime_scope_kind=1
      AND s.runtime_scope_world_id=v.world_id AND s.runtime_scope_channel_id=v.channel_id
      AND c.eligible AND c.world_id=v.world_id AND c.holder_game_session_id=s.game_session_id
      AND c.lease_generation=s.character_lease_generation
      AND a.state=1 AND a.ownership_generation=s.scope_ownership_generation
    FOR SHARE OF s,c,a;

    INSERT INTO game_captain_iglue_chest_stock AS stock(world_id, channel_id, collected_at)
    VALUES (stock_world, stock_channel, greatest(NEW.values_after[1], 1))
    ON CONFLICT (world_id, channel_id) DO UPDATE SET collected_at=EXCLUDED.collected_at
      WHERE stock.collected_at = 0;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'Captain Iglue chest already collected' USING ERRCODE='23514',
            CONSTRAINT='game_captain_iglue_stock_available';
    END IF;
    RETURN NEW;
END $$;
DO $$ BEGIN
    EXECUTE format('ALTER FUNCTION game_captain_iglue_collect_stock() SET search_path=pg_catalog,%I,pg_temp', current_schema());
END $$;
REVOKE ALL ON FUNCTION game_captain_iglue_collect_stock() FROM PUBLIC;
CREATE TRIGGER game_captain_iglue_collect_stock AFTER INSERT ON game_character_quest_receipts
FOR EACH ROW WHEN (NEW.transition_key='oteryn:quest-callback/captain-iglues-left-chest')
EXECUTE FUNCTION game_captain_iglue_collect_stock();

-- Restock within the transaction that first activates the epoch.
CREATE FUNCTION game_captain_iglue_reset_stock() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
    UPDATE game_captain_iglue_chest_stock SET collected_at=0
    WHERE world_id=NEW.world_id AND collected_at<>0;
    RETURN NEW;
END $$;
DO $$ BEGIN
    EXECUTE format('ALTER FUNCTION game_captain_iglue_reset_stock() SET search_path=pg_catalog,%I,pg_temp', current_schema());
END $$;
REVOKE ALL ON FUNCTION game_captain_iglue_reset_stock() FROM PUBLIC;
CREATE TRIGGER game_captain_iglue_reset_stock AFTER UPDATE OF phase ON game_world_reset_jobs
FOR EACH ROW WHEN (OLD.phase <> 'ACTIVATED' AND NEW.phase = 'ACTIVATED')
EXECUTE FUNCTION game_captain_iglue_reset_stock();
