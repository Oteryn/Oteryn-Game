-- The Store's Death Redemption: the experience of one death that all regular
-- blessings would have saved. The death writes the amount; the service uses it once.
ALTER TABLE game_store_service_purchases DROP CONSTRAINT game_store_service_purchase_effect;
ALTER TABLE game_store_service_purchases
    ADD CONSTRAINT game_store_service_purchase_effect CHECK ((kind='PREY_WILDCARDS' AND amount IN (5,20) AND reset_epoch IS NULL AND cardinality(blessing_keys)=0)
        OR (kind='XP_BOOST' AND amount BETWEEN 1 AND 5 AND reset_epoch IS NOT NULL AND cardinality(blessing_keys)=0)
        OR (kind='BLESSINGS' AND amount IN (1,5) AND reset_epoch IS NULL
            AND cardinality(blessing_keys) IN (1,8) AND array_position(blessing_keys,NULL) IS NULL)
        OR (kind IN ('WEEKLY_TASK_EXPANSION','TEMPLE_TELEPORT','MAIN_CHARACTER_CHANGE','DEATH_REDEMPTION')
            AND amount=1 AND reset_epoch IS NULL AND cardinality(blessing_keys)=0)
        OR (kind='INSTANT_REWARD_ACCESS' AND amount IN (1,30) AND reset_epoch IS NULL AND cardinality(blessing_keys)=0)
        OR (kind='PREMIUM_TIME' AND amount IN (30,90,180,360) AND reset_epoch IS NULL AND cardinality(blessing_keys)=0));
CREATE UNIQUE INDEX game_store_death_redemption_pending
    ON game_store_service_purchases(character_id) WHERE operation_id IS NULL AND kind='DEATH_REDEMPTION';

-- A death with all regular blessings, or on a Retro Hardcore PvP World, has no row.
CREATE TABLE game_character_death_redemptions (
    death_occurrence_id uuid PRIMARY KEY REFERENCES game_character_death_receipts(death_occurrence_id),
    character_id uuid NOT NULL,
    redeemable_experience bigint NOT NULL CHECK (redeemable_experience > 0),
    died_at_ms bigint NOT NULL CHECK (died_at_ms > 0)
);
CREATE INDEX game_character_death_redemptions_latest
    ON game_character_death_redemptions(character_id, died_at_ms DESC);

CREATE TABLE game_store_death_redemption_uses (
    death_occurrence_id uuid PRIMARY KEY REFERENCES game_character_death_redemptions(death_occurrence_id),
    purchase_id uuid NOT NULL UNIQUE REFERENCES game_store_service_purchases(purchase_id)
);

REVOKE ALL ON game_character_death_redemptions, game_store_death_redemption_uses FROM PUBLIC;
GRANT SELECT, INSERT ON game_character_death_redemptions, game_store_death_redemption_uses
    TO oteryn_game_runtime;
GRANT SELECT ON game_character_death_redemptions, game_store_death_redemption_uses
    TO oteryn_game_control;
CREATE TRIGGER game_character_death_redemption_immutable
    BEFORE UPDATE OR DELETE OR TRUNCATE ON game_character_death_redemptions FOR EACH STATEMENT
    EXECUTE FUNCTION game_daily_reward_immutable();
CREATE TRIGGER game_store_death_redemption_use_immutable
    BEFORE UPDATE OR DELETE OR TRUNCATE ON game_store_death_redemption_uses FOR EACH STATEMENT
    EXECUTE FUNCTION game_daily_reward_immutable();
