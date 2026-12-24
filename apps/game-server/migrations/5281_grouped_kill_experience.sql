-- XP of several kills in one receipt (design 8.2).
--
-- A Character revision has exactly one receipt, so a save that pays many kills to one
-- Character writes one receipt with the sum. Each reward keeps its own row and its own
-- occurrence id here: it is paid once, whether alone or in a group.
-- The revision chain guard does not change: a group is one ordinary XP receipt.
-- Rollback: a new migration, only while no grouped member row exists.

CREATE TABLE game_character_xp_receipt_rewards (
    reward_occurrence_id UUID PRIMARY KEY CHECK (game_character_is_uuid_v7(reward_occurrence_id)),
    group_occurrence_id UUID NOT NULL REFERENCES game_character_xp_receipts(reward_occurrence_id),
    character_id UUID NOT NULL REFERENCES game_character_roots(character_id),
    amount BIGINT NOT NULL CHECK (amount > 0),
    CHECK (reward_occurrence_id <> group_occurrence_id)
);
CREATE INDEX game_character_xp_receipt_rewards_group
    ON game_character_xp_receipt_rewards(group_occurrence_id);
CREATE TRIGGER game_character_xp_receipt_rewards_immutable BEFORE UPDATE OR DELETE
    ON game_character_xp_receipt_rewards FOR EACH ROW EXECUTE FUNCTION game_character_immutable();
CREATE TRIGGER game_character_xp_receipt_rewards_no_truncate BEFORE TRUNCATE
    ON game_character_xp_receipt_rewards EXECUTE FUNCTION game_character_reject_truncate();

-- One occurrence is paid in one place. The writers of both places hold the lock of the
-- Character root, so neither can miss a row the other is about to commit.
CREATE FUNCTION game_character_xp_reward_once() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF (TG_TABLE_NAME = 'game_character_xp_receipts' AND EXISTS (
            SELECT 1 FROM game_character_xp_receipt_rewards r
             WHERE r.reward_occurrence_id = NEW.reward_occurrence_id))
       OR (TG_TABLE_NAME = 'game_character_xp_receipt_rewards' AND EXISTS (
            SELECT 1 FROM game_character_xp_receipts x
             WHERE x.reward_occurrence_id = NEW.reward_occurrence_id)) THEN
        RAISE EXCEPTION 'this experience reward is already paid' USING ERRCODE = '23505';
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER game_character_xp_receipt_reward_once BEFORE INSERT
    ON game_character_xp_receipts FOR EACH ROW EXECUTE FUNCTION game_character_xp_reward_once();
CREATE TRIGGER game_character_xp_group_reward_once BEFORE INSERT
    ON game_character_xp_receipt_rewards FOR EACH ROW EXECUTE FUNCTION game_character_xp_reward_once();

-- At commit the rewards of a group are of its Character and add up to its amount.
CREATE FUNCTION game_character_xp_group_complete() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM game_character_xp_receipts x
         WHERE x.reward_occurrence_id = NEW.group_occurrence_id
           AND x.character_id = NEW.character_id
           AND x.experience_awarded = (SELECT sum(r.amount) FROM game_character_xp_receipt_rewards r
                                        WHERE r.group_occurrence_id = NEW.group_occurrence_id)) THEN
        RAISE EXCEPTION 'grouped experience and its rewards disagree' USING ERRCODE = '23514';
    END IF;
    RETURN NULL;
END $$;
CREATE CONSTRAINT TRIGGER game_character_xp_group_complete
    AFTER INSERT ON game_character_xp_receipt_rewards DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION game_character_xp_group_complete();

-- A member of a kill names its receipt or its reward in a group, never both.
ALTER TABLE game_party_kill_xp_members ADD COLUMN grouped_reward_id UUID UNIQUE
    REFERENCES game_character_xp_receipt_rewards(reward_occurrence_id);
DO $$
DECLARE v_name TEXT;
BEGIN
    SELECT c.conname INTO STRICT v_name FROM pg_constraint c
     WHERE c.conrelid = 'game_party_kill_xp_members'::regclass AND c.contype = 'c'
       AND pg_get_constraintdef(c.oid) LIKE '%xp_awarded = 0%'
       AND pg_get_constraintdef(c.oid) LIKE '%reward_occurrence_id IS NULL%';
    EXECUTE format('ALTER TABLE game_party_kill_xp_members DROP CONSTRAINT %I', v_name);
END $$;
ALTER TABLE game_party_kill_xp_members ADD CONSTRAINT game_party_kill_xp_member_one_reward CHECK (
    num_nonnulls(reward_occurrence_id, grouped_reward_id) = CASE WHEN xp_awarded = 0 THEN 0 ELSE 1 END);

-- game_party_kill_xp_complete compares members with single receipts; this is the same
-- comparison for grouped ones. The member count stays with the older function.
CREATE FUNCTION game_party_kill_xp_grouped_complete() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM game_character_xp_receipt_rewards r
                    WHERE r.reward_occurrence_id = NEW.grouped_reward_id
                      AND r.character_id = NEW.character_id AND r.amount = NEW.xp_awarded) THEN
        RAISE EXCEPTION 'party kill XP audit and grouped receipts disagree' USING ERRCODE = '23514';
    END IF;
    RETURN NULL;
END $$;
CREATE CONSTRAINT TRIGGER game_party_kill_xp_grouped_complete
    AFTER INSERT ON game_party_kill_xp_members DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW WHEN (NEW.grouped_reward_id IS NOT NULL)
    EXECUTE FUNCTION game_party_kill_xp_grouped_complete();

DO $$
DECLARE v_function TEXT;
BEGIN
    FOREACH v_function IN ARRAY ARRAY[
        'game_character_xp_reward_once()',
        'game_character_xp_group_complete()',
        'game_party_kill_xp_grouped_complete()'
    ] LOOP
        EXECUTE format('ALTER FUNCTION %s SET search_path = pg_catalog, %I, pg_temp', v_function, current_schema());
        EXECUTE format('REVOKE ALL ON FUNCTION %s FROM PUBLIC', v_function);
    END LOOP;
END $$;
REVOKE ALL ON game_character_xp_receipt_rewards FROM PUBLIC;
GRANT SELECT, INSERT ON game_character_xp_receipt_rewards TO oteryn_game_runtime;
GRANT SELECT ON game_character_xp_receipt_rewards TO oteryn_game_control;
