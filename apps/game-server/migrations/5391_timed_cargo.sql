-- Snapshot custody at transport, before the parcel can be unpacked or the
-- next purchase made. Old immutable receipts contain no custody evidence.
ALTER TABLE game_mail_operations ADD COLUMN timed_cargo UUID[] NOT NULL DEFAULT '{}';
ALTER TABLE game_temple_scroll_uses
    ADD COLUMN timed_cargo UUID[] NOT NULL DEFAULT '{}',
    ADD COLUMN temple INTEGER[] CHECK (array_length(temple, 1) = 3);

CREATE INDEX game_mail_operations_timed_cargo ON game_mail_operations USING gin(timed_cargo);
CREATE INDEX game_temple_scroll_uses_timed_cargo ON game_temple_scroll_uses USING gin(timed_cargo);

-- The existing posting and scroll owners prove the root, character, command
-- and transaction. Never accept a caller-supplied list of item identities.
CREATE FUNCTION game_mail_capture_timed_cargo() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
BEGIN
    WITH RECURSIVE parcel(item) AS (
        SELECT NEW.root_item_instance_id
        UNION
        SELECT n.item_instance_id FROM public.game_item_nested_entries n
        JOIN parcel p ON n.parent_item_instance_id=p.item
        WHERE n.world_id=NEW.world_id
    )
    SELECT ARRAY(SELECT p.item FROM parcel p
        JOIN public.game_spell_item_temporal_schedules s ON s.item_instance_id=p.item
        ORDER BY p.item) INTO NEW.timed_cargo;
    RETURN NEW;
END $$;

CREATE FUNCTION game_scroll_capture_timed_cargo() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
BEGIN
    SELECT ARRAY(SELECT c.item FROM public.game_character_roots r
        CROSS JOIN LATERAL public.game_quest_callback_carried(r.character_id,r.world_id) c
        JOIN public.game_spell_item_temporal_schedules s ON s.item_instance_id=c.item
        WHERE r.character_id=NEW.character_id ORDER BY c.item) INTO NEW.timed_cargo;
    RETURN NEW;
END $$;

REVOKE ALL ON FUNCTION game_mail_capture_timed_cargo(), game_scroll_capture_timed_cargo() FROM PUBLIC;
CREATE TRIGGER game_mail_capture_timed_cargo BEFORE INSERT ON game_mail_operations
    FOR EACH ROW EXECUTE FUNCTION game_mail_capture_timed_cargo();
CREATE TRIGGER game_scroll_capture_timed_cargo BEFORE INSERT ON game_temple_scroll_uses
    FOR EACH ROW EXECUTE FUNCTION game_scroll_capture_timed_cargo();
