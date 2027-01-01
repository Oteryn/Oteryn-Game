-- Crystal 201189f8 src/game/game.cpp:2761-2767: furniture that can be wrapped leaves an NPC shop
-- as one decoration kit for each unit, and every kit remembers its furniture. A hireling's kit
-- keeps its own origin row (0721); that proof stays as it is.
CREATE TABLE game_house_shop_kits (
    item_instance_id UUID PRIMARY KEY REFERENCES game_item_instances(item_instance_id),
    mint_transaction_id UUID NOT NULL REFERENCES game_npc_trades(transaction_id),
    target_key TEXT NOT NULL CHECK (target_key<>'oteryn:item.tibia.i23398'),
    created_xact_id XID8 NOT NULL DEFAULT pg_current_xact_id()
);
CREATE INDEX game_house_shop_kits_trade ON game_house_shop_kits(mint_transaction_id);
COMMENT ON TABLE game_house_shop_kits IS
    'Furniture inside a decoration kit bought at an NPC shop, written once beside its trade.';

-- The trade guards already prove the price, the coins, the lines and the place of every bought
-- item. This proof adds that the trade minted this kit and that all its units hold one furniture.
CREATE FUNCTION game_house_shop_kit_proven() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
    IF NEW.created_xact_id<>pg_current_xact_id()
       OR NOT game_house_native_wrap_eligible(NEW.target_key)
       OR EXISTS (SELECT 1 FROM game_house_furniture_kit_origins o
                  WHERE o.item_instance_id=NEW.item_instance_id)
       OR NOT EXISTS (
        SELECT 1 FROM game_npc_trades t
        JOIN game_npc_trade_lines l ON l.transaction_id=t.transaction_id
        JOIN game_item_instances i ON i.item_instance_id=l.item_instance_id
        WHERE t.transaction_id=NEW.mint_transaction_id AND l.item_instance_id=NEW.item_instance_id
          AND t.created_xact_id=pg_current_xact_id()
          AND t.side=1 AND NOT t.sell_all AND t.house_key IS NULL
          AND t.npc_key !~ '^oteryn:npc\.hireling:'
          AND t.item_units=t.quantity AND t.fluid_subtype IS NULL AND t.full_charges IS NULL
          AND t.item_definition_family='Item' AND t.item_definition_revision_ref='definition-r1'
          AND t.item_definition_production_key='oteryn:item.tibia.i23398'
          AND l.line_kind=4 AND l.quantity_after=1
          AND i.world_id=t.world_id AND i.lifecycle=1 AND i.quantity=1 AND i.state_revision=1
          AND i.definition_family='Item' AND i.definition_revision_ref='definition-r1'
          AND i.definition_production_key='oteryn:item.tibia.i23398'
          AND i.minted_transaction_id=t.transaction_id AND i.last_transaction_id IS NULL
          AND (SELECT count(*) FROM game_house_shop_kits k
               WHERE k.mint_transaction_id=t.transaction_id AND k.target_key=NEW.target_key)=t.item_units
          AND EXISTS (SELECT 1 FROM game_item_audit_outbox a
               WHERE a.transaction_id=t.transaction_id AND a.event_id=t.event_id
                 AND a.envelope_sha256=t.envelope_sha256)) THEN
        RAISE EXCEPTION 'a shop furniture kit requires its NPC trade' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER game_house_shop_kit_immutable BEFORE UPDATE OR DELETE ON game_house_shop_kits
    FOR EACH ROW EXECUTE FUNCTION game_item_immutable();
CREATE TRIGGER game_house_shop_kit_no_truncate BEFORE TRUNCATE ON game_house_shop_kits
    FOR EACH STATEMENT EXECUTE FUNCTION game_item_reject_truncate();
CREATE TRIGGER game_house_shop_kit_stamp BEFORE INSERT ON game_house_shop_kits
    FOR EACH ROW EXECUTE FUNCTION game_item_stamp_created_xact_id();
CREATE CONSTRAINT TRIGGER game_house_shop_kit_proven AFTER INSERT ON game_house_shop_kits
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_house_shop_kit_proven();
DO $$ BEGIN
    EXECUTE format('ALTER FUNCTION game_house_shop_kit_proven() SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $$;
REVOKE ALL ON game_house_shop_kits FROM PUBLIC;
REVOKE ALL ON FUNCTION game_house_shop_kit_proven() FROM PUBLIC;
GRANT SELECT, INSERT ON game_house_shop_kits TO oteryn_game_runtime;

DO $migration$ DECLARE body TEXT; needle TEXT; BEGIN
    -- Every unwrap check and the furniture list read the target through this function.
    SELECT pg_get_functiondef('game_house_quest_furniture_target(uuid)'::regprocedure) INTO STRICT body;
    needle := ' SELECT claim.target_key';
    IF strpos(body,needle)=0 THEN RAISE EXCEPTION 'missing kit target owner'; END IF;
    EXECUTE replace(body,needle,
        ' SELECT s.target_key FROM game_house_shop_kits s WHERE s.item_instance_id=p_item UNION ALL'||needle);
END $migration$;
