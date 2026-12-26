-- Crystal data/modules/scripts/gamestore/init.lua:1761-1807: Store furniture arrives as a
-- decoration kit that remembers its furniture. src/game/game.cpp:4897-5083: only its owner
-- unwraps it, wraps it back or carries it away, and the furniture stays theirs in the House.
CREATE TABLE game_house_store_kits (
    item_instance_id UUID PRIMARY KEY REFERENCES game_item_instances(item_instance_id),
    operation_id UUID NOT NULL UNIQUE,
    target_key TEXT NOT NULL CHECK (target_key<>'oteryn:item.tibia.i23398'),
    created_xact_id XID8 NOT NULL DEFAULT pg_current_xact_id()
);
COMMENT ON TABLE game_house_store_kits IS
    'Furniture inside a Store decoration kit, written once beside its delivery receipt.';

CREATE FUNCTION game_house_store_kit_proven() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
    IF NEW.created_xact_id<>pg_current_xact_id()
       OR NOT game_house_native_wrap_eligible(NEW.target_key)
       OR NOT EXISTS (
        SELECT 1 FROM store_delivery_receipts r
        JOIN game_item_instances i ON i.item_instance_id=r.item_instance_id
        JOIN game_item_bindings b ON b.item_instance_id=i.item_instance_id
        WHERE r.operation_id=NEW.operation_id AND r.item_instance_id=NEW.item_instance_id
          AND i.world_id=r.world_id AND i.lifecycle=1 AND i.quantity=1 AND i.state_revision=1
          AND i.definition_family='Item' AND i.definition_revision_ref='definition-r1'
          AND i.definition_production_key='oteryn:item.tibia.i23398'
          AND b.cause='STORE_PURCHASE' AND b.character_id=r.character_id AND b.world_id=r.world_id) THEN
        RAISE EXCEPTION 'a Store furniture kit requires its delivery receipt' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END $$;
CREATE TRIGGER game_house_store_kit_immutable BEFORE UPDATE OR DELETE ON game_house_store_kits
    FOR EACH ROW EXECUTE FUNCTION game_item_immutable();
CREATE TRIGGER game_house_store_kit_no_truncate BEFORE TRUNCATE ON game_house_store_kits
    FOR EACH STATEMENT EXECUTE FUNCTION game_item_reject_truncate();
CREATE TRIGGER game_house_store_kit_stamp BEFORE INSERT ON game_house_store_kits
    FOR EACH ROW EXECUTE FUNCTION game_item_stamp_created_xact_id();
CREATE CONSTRAINT TRIGGER game_house_store_kit_proven AFTER INSERT ON game_house_store_kits
    DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION game_house_store_kit_proven();
DO $$ BEGIN
    EXECUTE format('ALTER FUNCTION game_house_store_kit_proven() SET search_path=pg_catalog,%I,pg_temp',current_schema());
END $$;
REVOKE ALL ON game_house_store_kits FROM PUBLIC;
REVOKE ALL ON FUNCTION game_house_store_kit_proven() FROM PUBLIC;
GRANT SELECT, INSERT ON game_house_store_kits TO oteryn_game_runtime;

DO $migration$ DECLARE body TEXT; needle TEXT; BEGIN
    -- Every unwrap check and the furniture list read the target through this function.
    SELECT pg_get_functiondef('game_house_quest_furniture_target(uuid)'::regprocedure) INTO STRICT body;
    needle := ' SELECT claim.target_key';
    IF strpos(body,needle)=0 THEN RAISE EXCEPTION 'missing kit target owner'; END IF;
    EXECUTE replace(body,needle,
        ' SELECT k.target_key FROM game_house_store_kits k WHERE k.item_instance_id=p_item UNION ALL'||needle);

    -- The bound furniture may stand in a House of its World while the buyer can reclaim it.
    SELECT pg_get_functiondef('game_daily_reward_bound_custody(uuid)'::regprocedure) INTO STRICT body;
    needle := '    current_item:=p_item;';
    IF strpos(body,needle)=0 THEN RAISE EXCEPTION 'missing bound item custody'; END IF;
    EXECUTE replace(body,needle,$custody$    IF b.cause='STORE_PURCHASE' AND EXISTS(
        SELECT 1 FROM public.game_house_store_kits k
        JOIN public.game_item_house_interior_locations h USING(item_instance_id)
        JOIN public.game_item_house_reclaim_provenance p USING(item_instance_id)
        WHERE k.item_instance_id=p_item AND h.world_id=b.world_id
          AND p.reclaim_subject_character_id=b.character_id) THEN
        RETURN;
    END IF;
$custody$||needle);

    -- Name the refusal before the custody proof would abort the whole command.
    SELECT pg_get_functiondef(p.oid) INTO STRICT body FROM pg_proc p
        WHERE p.proname='game_house_furniture_wrap' AND p.pronamespace=current_schema()::regnamespace;
    needle := ' IF i.quantity<>1 OR i.definition_family<>''Item''';
    IF strpos(body,needle)=0 THEN RAISE EXCEPTION 'missing furniture wrap owner'; END IF;
    EXECUTE replace(body,needle,$wrap$ IF EXISTS(SELECT 1 FROM game_item_bindings b WHERE b.item_instance_id=p_item AND b.character_id<>p_character)
  THEN RAISE EXCEPTION 'WRAP_NOT_WRAPABLE'; END IF;
$wrap$||needle);

    SELECT pg_get_functiondef(p.oid) INTO STRICT body FROM pg_proc p
        WHERE p.proname='game_house_item_apply' AND p.pronamespace=current_schema()::regnamespace;
    needle := ' IF EXISTS(SELECT 1 FROM game_item_container_entries WHERE parent_item_instance_id=i.item_instance_id)';
    IF strpos(body,needle)=0 THEN RAISE EXCEPTION 'missing House item owner'; END IF;
    EXECUTE replace(body,needle,$item$ IF EXISTS(SELECT 1 FROM game_item_bindings b WHERE b.item_instance_id=i.item_instance_id
   AND (b.character_id<>v.character_id OR (p_shape=5
    AND NOT EXISTS(SELECT 1 FROM game_house_store_kits k WHERE k.item_instance_id=b.item_instance_id))))
  THEN RAISE EXCEPTION 'NO_ACCESS';END IF;
$item$||needle);
END $migration$;

-- The Gold Pouch is sold once per Character: a paid pouch on its way holds the
-- reservation, a delivered one its Character binding.
ALTER TABLE game_store_item_reservations ADD COLUMN unique_item text
  CHECK (unique_item IS NULL OR octet_length(unique_item) BETWEEN 1 AND 128);
CREATE INDEX game_item_bindings_character ON game_item_bindings(character_id);
