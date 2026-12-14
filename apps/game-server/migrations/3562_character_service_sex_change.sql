ALTER TABLE game_character_service_changes
    ADD COLUMN old_sex SMALLINT,
    ADD COLUMN new_sex SMALLINT,
    DROP CONSTRAINT game_character_service_changes_purpose_check;

-- 2831 left the original transition-shape constraint unnamed.
DO $$
DECLARE shape NAME;
BEGIN
    SELECT conname INTO STRICT shape FROM pg_constraint
    WHERE conrelid='game_character_service_changes'::regclass AND contype='c'
      AND pg_get_constraintdef(oid) LIKE '%RENAME%old_lifecycle%';
    EXECUTE format('ALTER TABLE game_character_service_changes DROP CONSTRAINT %I', shape);
END $$;

ALTER TABLE game_character_service_changes
    ADD CONSTRAINT game_character_service_changes_shape CHECK (
        (purpose='SEX_CHANGE' AND old_lifecycle=1 AND new_lifecycle=1 AND old_name=new_name
         AND old_sex IS NOT NULL AND new_sex IS NOT NULL
         AND old_sex IN (1,2) AND new_sex IN (1,2) AND old_sex<>new_sex)
        OR (old_sex IS NULL AND new_sex IS NULL AND (
            (purpose='RENAME' AND old_lifecycle=1 AND new_lifecycle=1 AND game_character_name_key(old_name)<>game_character_name_key(new_name))
            OR (purpose='SCHEDULE' AND old_lifecycle=1 AND new_lifecycle=3 AND old_name=new_name)
            OR (purpose='CANCEL' AND old_lifecycle=3 AND new_lifecycle=1 AND old_name=new_name)
            OR (purpose='FINALIZE' AND old_lifecycle=3 AND new_lifecycle=4 AND old_name=new_name)
        ))
    );

-- Keep every existing root guard and handle sex changes before any of its other paths.
DO $$
DECLARE body TEXT;
BEGIN
    SELECT pg_get_functiondef('game_character_root_revision_guard()'::regprocedure) INTO STRICT body;
    body := replace(body, E'BEGIN\n', $guard$BEGIN
    IF TG_OP='UPDATE' AND NEW.sex IS DISTINCT FROM OLD.sex THEN
        IF (to_jsonb(NEW)-ARRAY['sex','name_key','character_revision'])=(to_jsonb(OLD)-ARRAY['sex','name_key','character_revision'])
           AND EXISTS (
            SELECT 1 FROM game_character_service_changes t
            WHERE t.character_id=OLD.character_id AND t.purpose='SEX_CHANGE'
              AND t.old_revision=OLD.character_revision AND t.new_revision=NEW.character_revision
              AND t.old_sex=OLD.sex AND t.new_sex=NEW.sex
              AND t.created_xact_id=pg_current_xact_id()
           ) THEN RETURN NEW; END IF;
        RAISE EXCEPTION 'Character sex change requires its exact service transition' USING ERRCODE='23514';
    END IF;
$guard$);
    EXECUTE body;
END $$;

DROP TRIGGER game_character_sex_immutable ON game_character_roots;
GRANT UPDATE(sex) ON game_character_roots TO oteryn_game_runtime;

-- Store keeps the customization with the purchase key before requesting a debit.
CREATE TABLE game_store_character_service_reservations (
    purchase_request_id UUID PRIMARY KEY REFERENCES store_purchase_requests,
    character_id UUID NOT NULL REFERENCES game_character_roots,
    world_id UUID NOT NULL CHECK(game_character_is_uuid_v7(world_id)),
    requested_name TEXT CHECK(game_character_is_name(requested_name)),
    name_key TEXT GENERATED ALWAYS AS (game_character_name_key(requested_name)) STORED,
    old_sex SMALLINT CHECK(old_sex IN (1,2)),
    new_sex SMALLINT CHECK(new_sex IN (1,2)),
    state SMALLINT NOT NULL DEFAULT 1 CHECK(state IN (1,2,3)),
    CHECK ((requested_name IS NOT NULL AND old_sex IS NULL AND new_sex IS NULL)
        OR (requested_name IS NULL AND old_sex IS NOT NULL AND new_sex IS NOT NULL AND old_sex<>new_sex))
);
CREATE INDEX game_store_character_service_by_character
    ON game_store_character_service_reservations(character_id);
CREATE UNIQUE INDEX game_store_character_service_pending_character
    ON game_store_character_service_reservations(character_id) WHERE state=1;
CREATE UNIQUE INDEX game_store_character_service_pending_name
    ON game_store_character_service_reservations(name_key) WHERE state=1 AND name_key IS NOT NULL;
REVOKE ALL ON game_store_character_service_reservations FROM PUBLIC;
GRANT SELECT ON game_store_character_service_reservations TO oteryn_game_runtime;
GRANT INSERT(purchase_request_id,character_id,world_id,requested_name,old_sex,new_sex)
    ON game_store_character_service_reservations TO oteryn_game_runtime;
GRANT UPDATE(state) ON game_store_character_service_reservations TO oteryn_game_runtime;
GRANT SELECT ON game_store_character_service_reservations TO oteryn_game_control;

CREATE FUNCTION game_store_character_service_reservation_proven() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
BEGIN
    IF OLD.state=1 AND NEW.state=2 AND EXISTS (
        SELECT 1 FROM store_delivery_receipts r WHERE r.purchase_request_id=NEW.purchase_request_id
            AND r.entitlement_key='store-character-service'
    ) THEN RETURN NULL; END IF;
    IF OLD.state=1 AND NEW.state=3 AND EXISTS (
        SELECT 1 FROM store_purchase_requests p WHERE p.purchase_request_id=NEW.purchase_request_id
            AND p.state=2 AND (
                convert_from(p.answer,'UTF8')::jsonb->>'result' IN (
                    'STALE_QUOTE','OFFER_UNAVAILABLE','PURCHASE_DISABLED','INSUFFICIENT_BALANCE','ACCOUNT_RESTRICTED'
                ) OR EXISTS (
                    SELECT 1 FROM game_store_restore_conflicts r
                    WHERE r.operation_id=game_store_accepted_operation(p.answer)
                      AND r.delivery_operation_id IS NULL
                )
            )
    ) THEN RETURN NULL; END IF;
    RAISE EXCEPTION 'Character Store reservation requires a terminal decision' USING ERRCODE='23514';
END $$;
REVOKE ALL ON FUNCTION game_store_character_service_reservation_proven() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER game_store_character_service_reservation_proven
    AFTER UPDATE ON game_store_character_service_reservations DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION game_store_character_service_reservation_proven();

-- Release reservations for restored operations using the existing two-arrival-order owner.
DO $$
DECLARE body TEXT;
BEGIN
    SELECT pg_get_functiondef('game_store_release_restored_reservation(UUID)'::regprocedure) INTO STRICT body;
    body := replace(body, '    DELETE FROM game_character_store_cosmetics', $release$    UPDATE game_store_character_service_reservations SET state=3
        WHERE purchase_request_id=purchases[1] AND state=1;
    DELETE FROM game_character_store_cosmetics$release$);
    EXECUTE body;
END $$;

-- The namespace is common to creation, bootstrap, account services and Store.
CREATE FUNCTION game_store_character_service_name_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
BEGIN
    PERFORM pg_advisory_xact_lock(hashtextextended('oteryn:character-name:'||NEW.name_key,0));
    IF EXISTS (SELECT 1 FROM game_store_character_service_reservations
               WHERE name_key=NEW.name_key AND state=1) THEN
        RAISE EXCEPTION 'Character name reserved by Store' USING ERRCODE='23505';
    END IF;
    RETURN NEW;
END $$;
REVOKE ALL ON FUNCTION game_store_character_service_name_guard() FROM PUBLIC;
CREATE TRIGGER game_store_character_service_name_guard
    BEFORE INSERT ON game_character_name_reservations FOR EACH ROW
    EXECUTE FUNCTION game_store_character_service_name_guard();

-- An online purchase has its own issuer and proof. It shares the same revision
-- chain as the offline Character Authority command.
DO $$
DECLARE operation_shape NAME;
BEGIN
    SELECT conname INTO STRICT operation_shape FROM pg_constraint
    WHERE conrelid='game_character_service_changes'::regclass AND contype='c'
      AND pg_get_constraintdef(oid) LIKE '%FINALIZE%operation_id%';
    EXECUTE format('ALTER TABLE game_character_service_changes DROP CONSTRAINT %I', operation_shape);
END $$;
ALTER TABLE game_character_service_changes
    ADD COLUMN store_purchase_request_id UUID UNIQUE REFERENCES game_store_character_service_reservations,
    ADD CONSTRAINT game_character_service_change_authority CHECK (
        (store_purchase_request_id IS NULL AND (purpose='FINALIZE')=(operation_id IS NULL))
        OR (store_purchase_request_id IS NOT NULL AND operation_id IS NULL AND purpose IN ('RENAME','SEX_CHANGE'))
    );

ALTER TABLE store_delivery_receipts DROP CONSTRAINT store_delivery_payload_kind;
ALTER TABLE store_delivery_receipts ADD CONSTRAINT store_delivery_payload_kind CHECK (
    (item_instance_id IS NOT NULL AND entitlement_key IS NULL)
    OR (item_instance_id IS NULL AND entitlement_key = 'prey-list-expansion' AND purchase_request_id IS NULL)
    OR (item_instance_id IS NULL AND entitlement_key = 'charm-expansion' AND purchase_request_id IS NOT NULL)
    OR (item_instance_id IS NULL AND entitlement_key IS NULL AND purchase_request_id IS NOT NULL)
    OR (item_instance_id IS NULL AND entitlement_key LIKE 'store-cosmetic:%' AND purchase_request_id IS NOT NULL)
    OR (item_instance_id IS NULL AND entitlement_key LIKE 'store-blessing:%' AND purchase_request_id IS NOT NULL)
    OR (item_instance_id IS NULL AND entitlement_key = 'store-character-service' AND purchase_request_id IS NOT NULL)
);
CREATE UNIQUE INDEX store_character_service_purchase_receipt
    ON store_delivery_receipts(purchase_request_id) WHERE entitlement_key='store-character-service';
DROP TRIGGER store_hireling_delivery_proven ON store_delivery_receipts;
CREATE CONSTRAINT TRIGGER store_hireling_delivery_proven
    AFTER INSERT ON store_delivery_receipts DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW WHEN (
        NEW.purchase_request_id IS NOT NULL
        AND NEW.entitlement_key IS DISTINCT FROM 'charm-expansion'
        AND NEW.entitlement_key IS DISTINCT FROM 'store-character-service'
        AND (NEW.entitlement_key IS NULL OR (
            NEW.entitlement_key NOT LIKE 'store-cosmetic:%'
            AND NEW.entitlement_key NOT LIKE 'store-blessing:%'
        ))
    ) EXECUTE FUNCTION game_store_hireling_delivery_proven();

CREATE FUNCTION game_store_character_service_delivery_proven() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog,public AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM game_store_character_service_reservations s
        JOIN game_character_service_changes c ON c.store_purchase_request_id=s.purchase_request_id
        JOIN store_purchase_requests p ON p.purchase_request_id=s.purchase_request_id
        JOIN game_store_purchase_history h ON h.purchase_request_id=s.purchase_request_id
        JOIN game_character_roots r ON r.character_id=s.character_id
        JOIN store_receipt_outbox o ON o.operation_id=NEW.operation_id
        WHERE s.purchase_request_id=NEW.purchase_request_id AND s.state=2
          AND s.character_id=NEW.character_id AND c.character_id=s.character_id
          AND p.character_id=s.character_id AND h.character_id=s.character_id
          AND s.world_id=NEW.world_id AND r.world_id=s.world_id
          AND p.account_id=NEW.account_id AND h.account_id=p.account_id AND r.account_id=p.account_id
          AND p.state=2 AND game_store_accepted_operation(p.answer)=NEW.operation_id
          AND h.order_id::text=(convert_from(p.answer,'UTF8')::jsonb->>'order_id')
          AND h.currency='TIBIA_COIN' AND c.created_xact_id=pg_current_xact_id()
          AND (
              c.purpose='RENAME' AND h.offer_key='store:character-name-change'
              AND s.requested_name=c.new_name
              OR c.purpose='SEX_CHANGE' AND h.offer_key='store:character-sex-change'
              AND s.old_sex=c.old_sex AND s.new_sex=c.new_sex
          )
    ) THEN
        RAISE EXCEPTION 'Character Store delivery requires atomic authority transition and outbox' USING ERRCODE='23514';
    END IF;
    RETURN NULL;
END $$;
REVOKE ALL ON FUNCTION game_store_character_service_delivery_proven() FROM PUBLIC;
CREATE CONSTRAINT TRIGGER store_character_service_delivery_proven
    AFTER INSERT ON store_delivery_receipts DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW WHEN (NEW.entitlement_key='store-character-service')
    EXECUTE FUNCTION game_store_character_service_delivery_proven();

CREATE OR REPLACE FUNCTION game_character_service_change_proven() RETURNS trigger
LANGUAGE plpgsql SET search_path=pg_catalog,public AS $$
BEGIN
    IF NEW.store_purchase_request_id IS NOT NULL THEN
        IF NOT EXISTS (
            SELECT 1 FROM store_delivery_receipts d
            WHERE d.purchase_request_id=NEW.store_purchase_request_id
              AND d.character_id=NEW.character_id AND d.entitlement_key='store-character-service'
        ) THEN RAISE EXCEPTION 'service change requires its Store delivery receipt'; END IF;
    ELSIF NEW.operation_id IS NULL THEN
        IF NOT EXISTS (
            SELECT 1 FROM game_character_service_deletions d
            WHERE d.character_id=NEW.character_id AND d.finalized_at=NEW.occurred_at AND d.effective_at<=NEW.occurred_at
        ) THEN RAISE EXCEPTION 'service finalization requires its durable deadline'; END IF;
    ELSIF NOT EXISTS (
        SELECT 1 FROM game_character_service_receipts d
        CROSS JOIN LATERAL (SELECT convert_from(d.intent,'UTF8')::jsonb AS facts) i
        WHERE d.operation_id=NEW.operation_id AND d.result_code='CHAR_CMD_OK'
          AND d.created_xact_id=pg_current_xact_id()
          AND (i.facts->>'character_id')::uuid=NEW.character_id
          AND (i.facts->>'expected_character_revision')::numeric=NEW.old_revision
          AND d.command=CASE NEW.purpose
              WHEN 'RENAME' THEN 'RenameCharacter'
              WHEN 'SCHEDULE' THEN 'ScheduleCharacterDeletion'
              WHEN 'CANCEL' THEN 'CancelCharacterDeletion'
              WHEN 'SEX_CHANGE' THEN 'ChangeCharacterSex'
          END
          AND (NEW.purpose<>'SEX_CHANGE' OR (i.facts->>'requested_sex')::smallint=NEW.new_sex)
    ) THEN RAISE EXCEPTION 'service change requires its exact committed receipt'; END IF;
    IF NOT EXISTS (
        SELECT 1 FROM game_character_roots r
        WHERE r.character_id=NEW.character_id AND r.character_revision=NEW.new_revision
          AND r.name=NEW.new_name AND r.lifecycle=NEW.new_lifecycle
          AND (NEW.purpose<>'SEX_CHANGE' OR r.sex=NEW.new_sex)
    ) THEN RAISE EXCEPTION 'service root does not match its revision proof'; END IF;
    RETURN NULL;
END $$;
