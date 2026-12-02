-- Platform compares the exact request on replay, including its checkout World.
ALTER TABLE store_purchase_requests
    ADD COLUMN checkout_world_id UUID CHECK (game_character_is_uuid_v7(checkout_world_id));

DO $migration$
DECLARE
    body TEXT := pg_get_functiondef('game_store_purchase_transition()'::regprocedure);
    new_binding CONSTANT TEXT := 'NEW.binding_digest, NEW.created_at)';
    old_binding CONSTANT TEXT := 'OLD.binding_digest, OLD.created_at)';
BEGIN
    IF strpos(body, new_binding) = 0 OR strpos(body, old_binding) = 0 THEN
        RAISE EXCEPTION 'missing immutable Store purchase binding';
    END IF;
    EXECUTE replace(replace(body,
        new_binding, 'NEW.binding_digest, NEW.created_at, NEW.checkout_world_id)'),
        old_binding, 'OLD.binding_digest, OLD.created_at, OLD.checkout_world_id)');
END $migration$;
