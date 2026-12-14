-- Platform compares the exact request on replay, including its checkout World.
ALTER TABLE store_purchase_requests
    ADD COLUMN checkout_world_id UUID CHECK (game_character_is_uuid_v7(checkout_world_id));

-- Backfill legacy checkout Worlds.
ALTER TABLE store_purchase_requests DISABLE TRIGGER store_purchase_transition;
WITH checkout_worlds AS (
    SELECT p.purchase_request_id, COALESCE(
        (SELECT t.to_world_id FROM game_character_world_transfers t
         WHERE t.character_id = p.character_id
           AND t.occurred_at < checkout.checkout_second
         ORDER BY t.occurred_at DESC, t.new_revision DESC LIMIT 1),
        (SELECT c.world_id FROM game_character_creation_receipts c
         WHERE c.character_id = p.character_id)
    ) AS world_id
    FROM store_purchase_requests p
    CROSS JOIN LATERAL (
        SELECT extract(epoch FROM date_trunc('second', p.created_at))::bigint AS checkout_second
    ) checkout
    WHERE p.state = 1 AND p.checkout_world_id IS NULL
      -- Transfer timestamps cannot order events within the checkout second.
      AND NOT EXISTS (
          SELECT 1 FROM game_character_world_transfers t
          WHERE t.character_id = p.character_id AND t.occurred_at = checkout.checkout_second
      )
)
UPDATE store_purchase_requests p
SET checkout_world_id = w.world_id
FROM checkout_worlds w
WHERE p.purchase_request_id = w.purchase_request_id AND w.world_id IS NOT NULL;
ALTER TABLE store_purchase_requests ENABLE TRIGGER store_purchase_transition;

-- Extend the immutable purchase binding.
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
