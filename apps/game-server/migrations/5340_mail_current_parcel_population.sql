-- The Inbox ceiling counts what a delivered parcel still holds. Depot retrieval takes
-- descendants out, and those no longer use the recipient's room.
DO $migration$
DECLARE body TEXT; old TEXT; new TEXT;
BEGIN
    body := pg_get_functiondef('game_mail_posting_apply(uuid,uuid,numeric,uuid,uuid,uuid,uuid,uuid,text,bytea,bytea,uuid,bytea,jsonb,jsonb)'::regprocedure);
    old := 'COALESCE((SELECT sum(o.item_count-1) FROM game_mail_operations o JOIN game_item_character_inbox_locations l ON l.item_instance_id=o.root_item_instance_id AND l.character_id=p_recipient WHERE o.recipient_character_id=p_recipient),0)';
    new := '(WITH RECURSIVE held(item_instance_id) AS (
        SELECT e.item_instance_id FROM game_mail_operations o
          JOIN game_item_character_inbox_locations l ON l.item_instance_id=o.root_item_instance_id AND l.character_id=p_recipient
          JOIN game_item_nested_entries e ON e.parent_item_instance_id=l.item_instance_id
          WHERE o.recipient_character_id=p_recipient
        UNION
        SELECT e.item_instance_id FROM game_item_nested_entries e
          JOIN held h ON e.parent_item_instance_id=h.item_instance_id
      ) SELECT count(*) FROM held)';
    IF (length(body)-length(replace(body,old,'')))/length(old) <> 1 THEN
        RAISE EXCEPTION 'mail posting has an unknown Inbox ceiling';
    END IF;
    EXECUTE replace(body,old,new);
END $migration$;
