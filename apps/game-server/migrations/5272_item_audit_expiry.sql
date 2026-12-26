-- Expired audit events of finished items are deleted.
--
-- game_item_audit_outbox keeps one event for each item transaction. Its events may be read
-- for 90 days from occurred_at (DUR03_ONE_ITEM_DURABLE_AUDIT_RETENTION_V1 and _V2) and are
-- to be deleted then, but nothing did so: 0010 left the deletion to a later migration.
--
-- game_item_expire_audit is the only way to delete one. It takes an event when all of this
-- is true:
--   * its 90 days are over;
--   * its item is finished (lifecycle 2). A live corpse, a dropped item or a stack proves
--     its origin with its event, so the event stays as long as the item lives;
--   * it is the event of a loot MINT or of a decay. These are the events that grow with
--     every kill. The receipt keeps the digest, and a replay reads the receipt. The events
--     of a trade, a house or a player's death are still read back, so they stay;
--   * no legal hold names it.
-- An item, its receipts, reservations and move lines are never deleted here: no retention is
-- decided for them. So an ItemInstanceId stays used, the receipt keeps the TransactionId and
-- the EventId of its event, and the walk from an item back to the map item it was split from
-- finds every ancestor. The event of a player's death has an id of its own, so it is never
-- the event of a mint or a decay.
--
-- Rollback: a new migration that drops the two functions, the hold table and the index and
-- puts the body of game_item_audit_guard from 0010 back. Deleted events do not come back.

CREATE INDEX game_item_audit_outbox_expiry_idx ON game_item_audit_outbox (expires_at, event_id);

-- As game_account_bank_audit_legal_holds (0071).
CREATE TABLE game_item_audit_legal_holds (
    hold_id UUID PRIMARY KEY CHECK (game_character_is_uuid_v7(hold_id)),
    event_id UUID NOT NULL CHECK (game_character_is_uuid_v7(event_id)),
    reason TEXT NOT NULL CHECK (octet_length(reason) BETWEEN 1 AND 512),
    authorizing_actor TEXT NOT NULL CHECK (octet_length(authorizing_actor) BETWEEN 1 AND 128),
    started_at BIGINT NOT NULL CHECK (started_at >= 0),
    released_at BIGINT NULL CHECK (released_at IS NULL OR released_at >= started_at),
    released_by TEXT NULL CHECK (released_by IS NULL OR octet_length(released_by) BETWEEN 1 AND 128),
    CHECK ((released_at IS NULL) = (released_by IS NULL))
);
CREATE UNIQUE INDEX game_item_audit_one_active_hold
    ON game_item_audit_legal_holds (event_id) WHERE released_at IS NULL;

CREATE FUNCTION game_item_audit_hold_guard() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        -- The deletion takes this row lock too, and reads the holds after it has it.
        PERFORM 1 FROM game_item_audit_outbox WHERE event_id = NEW.event_id FOR UPDATE;
        IF NOT FOUND THEN
            RAISE EXCEPTION 'item audit event is not retained' USING ERRCODE = '23514';
        END IF;
        RETURN NEW;
    END IF;
    IF TG_OP = 'UPDATE' AND OLD.released_at IS NULL AND NEW.released_at IS NOT NULL
       AND (NEW.hold_id, NEW.event_id, NEW.reason, NEW.authorizing_actor, NEW.started_at)
           IS NOT DISTINCT FROM (OLD.hold_id, OLD.event_id, OLD.reason, OLD.authorizing_actor, OLD.started_at) THEN
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'item audit legal hold is append-only until its single release'
        USING ERRCODE = '23514';
END;
$$;
CREATE TRIGGER game_item_audit_hold_guard BEFORE INSERT OR UPDATE OR DELETE
    ON game_item_audit_legal_holds FOR EACH ROW EXECUTE FUNCTION game_item_audit_hold_guard();
CREATE TRIGGER game_item_audit_legal_holds_no_truncate BEFORE TRUNCATE
    ON game_item_audit_legal_holds FOR EACH STATEMENT EXECUTE FUNCTION game_item_reject_truncate();

-- The body of 0010 with a branch for DELETE. It holds for every role.
CREATE OR REPLACE FUNCTION game_item_audit_guard() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE' AND OLD.publication_state = 1 AND NEW.publication_state = 2
       AND (NEW.event_id, NEW.transaction_id, NEW.transaction_ordinal, NEW.transaction_count,
            NEW.event_type_id, NEW.schema_revision, NEW.retention_profile_id,
            NEW.item_instance_id, NEW.occurred_at, NEW.expires_at, NEW.envelope,
            NEW.envelope_sha256)
         IS NOT DISTINCT FROM
           (OLD.event_id, OLD.transaction_id, OLD.transaction_ordinal, OLD.transaction_count,
            OLD.event_type_id, OLD.schema_revision, OLD.retention_profile_id,
            OLD.item_instance_id, OLD.occurred_at, OLD.expires_at, OLD.envelope,
            OLD.envelope_sha256) THEN
        RETURN NEW;
    END IF;
    IF TG_OP = 'DELETE'
       AND OLD.expires_at <= floor(extract(epoch FROM clock_timestamp()) * 1000)::BIGINT
       AND EXISTS (SELECT 1 FROM game_item_instances i
                    WHERE i.item_instance_id = OLD.item_instance_id AND i.lifecycle = 2)
       AND NOT EXISTS (SELECT 1 FROM game_item_audit_legal_holds h
                        WHERE h.event_id = OLD.event_id AND h.released_at IS NULL) THEN
        RETURN OLD;
    END IF;
    RAISE EXCEPTION 'DUR-03 item audit record is immutable' USING ERRCODE = '23514';
END;
$$;

-- Operator-only: put a legal hold on an event that still exists. The same event, reason and
-- actor again return the active hold. EXECUTE is granted to no role here.
CREATE FUNCTION game_item_place_audit_legal_hold(p_event_id UUID, p_reason TEXT, p_actor TEXT)
RETURNS UUID LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE
    v_hold game_item_audit_legal_holds%ROWTYPE;
    v_hold_id UUID;
BEGIN
    -- Before the holds are read, so two callers come one after the other.
    PERFORM 1 FROM game_item_audit_outbox WHERE event_id = p_event_id FOR UPDATE;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'item audit event is not retained' USING ERRCODE = '23514';
    END IF;
    SELECT * INTO v_hold FROM game_item_audit_legal_holds
        WHERE event_id = p_event_id AND released_at IS NULL;
    IF FOUND THEN
        IF v_hold.reason = p_reason AND v_hold.authorizing_actor = p_actor THEN
            RETURN v_hold.hold_id;
        END IF;
        RAISE EXCEPTION 'item audit event already has an active legal hold' USING ERRCODE = '23505';
    END IF;
    INSERT INTO game_item_audit_legal_holds(hold_id, event_id, reason, authorizing_actor, started_at)
    VALUES (game_character_uuid_v7(), p_event_id, p_reason, p_actor,
        floor(extract(epoch FROM statement_timestamp()) * 1000)::BIGINT)
    RETURNING hold_id INTO v_hold_id;
    RETURN v_hold_id;
END;
$$;

-- Operator-only: release an active hold once. The event has its first expiry again.
CREATE FUNCTION game_item_release_audit_legal_hold(p_hold_id UUID, p_actor TEXT)
RETURNS VOID LANGUAGE plpgsql SECURITY DEFINER AS $$
BEGIN
    UPDATE game_item_audit_legal_holds
       SET released_at = greatest(started_at, floor(extract(epoch FROM statement_timestamp()) * 1000)::BIGINT),
           released_by = p_actor
     WHERE hold_id = p_hold_id AND released_at IS NULL;
    IF NOT FOUND THEN
        RAISE EXCEPTION 'item audit legal hold is not active' USING ERRCODE = '23514';
    END IF;
END;
$$;

-- Look at the next p_batch expired events after the given one, oldest first, and delete those
-- that may go. An event that has to stay is passed by, so it is not read again in this pass;
-- the caller begins again with NULL. A row that somebody has locked stays for the next pass.
CREATE FUNCTION game_item_expire_audit(p_after_expires BIGINT, p_after_event UUID, p_batch INTEGER)
RETURNS TABLE(looked_at BIGINT, deleted BIGINT, last_expires BIGINT, last_event UUID)
LANGUAGE plpgsql SECURITY DEFINER AS $$
DECLARE
    v_events UUID[];
    v_expires BIGINT[];
BEGIN
    IF p_batch IS NULL OR p_batch < 1 OR p_batch > 256
       OR (p_after_expires IS NULL) <> (p_after_event IS NULL) THEN
        RAISE EXCEPTION 'item audit expiry batch is out of bounds' USING ERRCODE = '22023';
    END IF;
    SELECT array_agg(s.event_id ORDER BY s.expires_at, s.event_id),
           array_agg(s.expires_at ORDER BY s.expires_at, s.event_id)
      INTO v_events, v_expires
      FROM (SELECT a.event_id, a.expires_at FROM game_item_audit_outbox a
             WHERE a.expires_at <= floor(extract(epoch FROM clock_timestamp()) * 1000)::BIGINT
               AND (a.expires_at, a.event_id)
                   > (COALESCE(p_after_expires, -1),
                      COALESCE(p_after_event, '00000000-0000-0000-0000-000000000000'::UUID))
             ORDER BY a.expires_at, a.event_id
             LIMIT p_batch) s;
    looked_at := COALESCE(cardinality(v_events), 0);
    deleted := 0;
    IF looked_at > 0 THEN
        last_expires := v_expires[looked_at::INTEGER];
        last_event := v_events[looked_at::INTEGER];
        SELECT array_agg(l.event_id) INTO v_events
          FROM (SELECT a.event_id FROM game_item_audit_outbox a
                 WHERE a.event_id = ANY(v_events)
                   AND EXISTS (SELECT 1 FROM game_item_instances i
                                WHERE i.item_instance_id = a.item_instance_id AND i.lifecycle = 2)
                   AND (EXISTS (SELECT 1 FROM game_item_mint_receipts m
                                 WHERE m.event_id = a.event_id AND m.transaction_id = a.transaction_id
                                   AND m.envelope_sha256 = a.envelope_sha256)
                     OR EXISTS (SELECT 1 FROM game_item_decay_retire_receipts d
                                 WHERE d.event_id = a.event_id AND d.transaction_id = a.transaction_id
                                   AND d.envelope_sha256 = a.envelope_sha256))
                 FOR UPDATE OF a SKIP LOCKED) l;
        -- A statement of its own: it sees a hold that was committed before the row lock.
        DELETE FROM game_item_audit_outbox a
         WHERE a.event_id = ANY(v_events)
           AND NOT EXISTS (SELECT 1 FROM game_item_audit_legal_holds h
                            WHERE h.event_id = a.event_id AND h.released_at IS NULL);
        GET DIAGNOSTICS deleted = ROW_COUNT;
    END IF;
    RETURN NEXT;
END;
$$;

DO $$ BEGIN
    EXECUTE format('ALTER FUNCTION game_item_audit_guard() SET search_path = %I, pg_temp', current_schema());
    EXECUTE format('ALTER FUNCTION game_item_audit_hold_guard() SET search_path = %I, pg_temp', current_schema());
    EXECUTE format('ALTER FUNCTION game_item_place_audit_legal_hold(uuid, text, text) SET search_path = pg_catalog, %I, pg_temp', current_schema());
    EXECUTE format('ALTER FUNCTION game_item_release_audit_legal_hold(uuid, text) SET search_path = pg_catalog, %I, pg_temp', current_schema());
    EXECUTE format('ALTER FUNCTION game_item_expire_audit(bigint, uuid, integer) SET search_path = pg_catalog, %I, pg_temp', current_schema());
END $$;

REVOKE ALL ON game_item_audit_legal_holds FROM PUBLIC;
REVOKE ALL ON FUNCTION
    game_item_audit_hold_guard(),
    game_item_place_audit_legal_hold(uuid, text, text),
    game_item_release_audit_legal_hold(uuid, text),
    game_item_expire_audit(bigint, uuid, integer)
FROM PUBLIC;
-- The runtime role still has no DELETE on the outbox.
GRANT EXECUTE ON FUNCTION game_item_expire_audit(bigint, uuid, integer) TO oteryn_game_runtime;
GRANT SELECT ON game_item_audit_legal_holds TO oteryn_game_control;
