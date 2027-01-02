-- The Store's Temple Teleport: a settled purchase is applied by the buyer's next
-- login, in the transaction that saves the temple as the Character's position.
ALTER TABLE game_store_service_purchases DROP CONSTRAINT game_store_service_purchase_effect;
ALTER TABLE game_store_service_purchases
    ADD CONSTRAINT game_store_service_purchase_effect CHECK ((kind='PREY_WILDCARDS' AND amount IN (5,20) AND reset_epoch IS NULL AND cardinality(blessing_keys)=0)
        OR (kind='XP_BOOST' AND amount BETWEEN 1 AND 5 AND reset_epoch IS NOT NULL AND cardinality(blessing_keys)=0)
        OR (kind='BLESSINGS' AND amount IN (1,5) AND reset_epoch IS NULL
            AND cardinality(blessing_keys) IN (1,8) AND array_position(blessing_keys,NULL) IS NULL)
        OR (kind IN ('WEEKLY_TASK_EXPANSION','TEMPLE_TELEPORT') AND amount=1 AND reset_epoch IS NULL AND cardinality(blessing_keys)=0)
        OR (kind='INSTANT_REWARD_ACCESS' AND amount IN (1,30) AND reset_epoch IS NULL AND cardinality(blessing_keys)=0)
        OR (kind='PREMIUM_TIME' AND amount IN (30,90,180,360) AND reset_epoch IS NULL AND cardinality(blessing_keys)=0));
CREATE UNIQUE INDEX game_store_temple_teleport_pending
    ON game_store_service_purchases(character_id) WHERE operation_id IS NULL AND kind='TEMPLE_TELEPORT';
CREATE INDEX game_store_temple_teleport_character
    ON game_store_service_purchases(character_id,world_id,purchase_id)
    WHERE operation_id IS NOT NULL AND kind='TEMPLE_TELEPORT';

CREATE TABLE game_store_temple_teleport_uses (
    purchase_id uuid PRIMARY KEY REFERENCES game_store_service_purchases(purchase_id),
    game_session_id uuid NOT NULL
);
REVOKE ALL ON game_store_temple_teleport_uses FROM PUBLIC;
GRANT SELECT, INSERT ON game_store_temple_teleport_uses TO oteryn_game_runtime;
GRANT SELECT ON game_store_temple_teleport_uses TO oteryn_game_control;

CREATE FUNCTION game_store_temple_teleport_use_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM public.game_store_service_purchases p
        JOIN public.game_character_last_positions l ON l.character_id=p.character_id AND l.world_id=p.world_id
        WHERE p.purchase_id=NEW.purchase_id AND p.operation_id IS NOT NULL AND p.kind='TEMPLE_TELEPORT'
          AND l.xmin=pg_current_xact_id()::xid
    ) THEN
        RAISE EXCEPTION 'a Temple Teleport is used with the position it saves' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_store_temple_teleport_use_guard() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER game_store_temple_teleport_use_guard
    AFTER INSERT ON game_store_temple_teleport_uses DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION game_store_temple_teleport_use_guard();
CREATE TRIGGER game_store_temple_teleport_use_immutable
    BEFORE UPDATE OR DELETE OR TRUNCATE ON game_store_temple_teleport_uses FOR EACH STATEMENT
    EXECUTE FUNCTION game_daily_reward_immutable();
